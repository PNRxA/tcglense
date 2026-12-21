//! Binder reads: the list (headers with counts, value and a preview) and the full detail
//! (every slot + a summary), the latter parameterised by who is looking so the public mirror
//! shares it without ever reading the owner's collection.

use std::collections::{HashMap, HashSet};

use axum::{Json, extract::State};
use sea_orm::sea_query::Expr;
use sea_orm::{
    ColumnTrait, ConnectionTrait, EntityTrait, JoinType, QueryFilter, QueryOrder, QuerySelect,
    RelationTrait,
};

use crate::auth::extractor::AuthUser;
use crate::entities::prelude::{Binder, BinderCard, Card};
use crate::entities::{binder, binder_card, card};
use crate::error::AppError;
use crate::extract::Path;
use crate::handlers::shared::valuation::{
    Valuation, cheapest_single_cents, format_cents, price_cents,
};
use crate::handlers::shared::{CardResponse, DataBody, require_game};
use crate::state::AppState;

use super::allocation::{allocated_rows, missing_slot_ids, owned_counts};
use super::fill::fill_copies;
use super::reservations::reserved_with_cards;
use super::{
    BINDER_PREVIEW_CARDS, BinderDetail, BinderPreviewCard, BinderReservedSlot, BinderResponse,
    BinderSlot, BinderSummary, MAX_BINDER_COVER_SLOTS, load_binder,
};

/// Who a binder detail is shaped for: its owner (collection-derived fields filled) or the
/// public (they are `null`, and the collection is never read).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BinderViewer {
    Owner,
    Public,
}

/// List binders
///
/// `GET /api/binders/{game}` -> the caller's binders for a game, most recently updated first,
/// each with its copy count, value and a preview of its first slots. Not paginated (≤ 100 per
/// game); returns `{ data: Binder[] }`.
#[utoipa::path(
    get,
    path = "/api/binders/{game}",
    tag = "Binders",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
    ),
    responses(
        (status = 200, description = "The caller's binders for the game, newest-updated first.", body = DataBody<Vec<BinderResponse>>),
        (status = 401, description = "Missing or invalid API key."),
        (status = 404, description = "Unknown game."),
    ),
)]
pub async fn list_binders(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(game): Path<String>,
) -> Result<Json<DataBody<Vec<BinderResponse>>>, AppError> {
    require_game(&game)?;
    let data = user_binders(&state.db, user.id, &game).await?;
    Ok(Json(DataBody { data }))
}

/// The body of [`list_binders`] (the game already checked), for an in-process caller too (the
/// MCP `list_binders`): the user's binders of `game`, most recently updated first, shaped by
/// [`binder_headers`]. Unpaged — at most `MAX_BINDERS_PER_GAME`.
pub(crate) async fn user_binders<C: ConnectionTrait>(
    db: &C,
    user_id: i32,
    game: &str,
) -> Result<Vec<BinderResponse>, AppError> {
    let binders = Binder::find()
        .filter(binder::Column::UserId.eq(user_id))
        .filter(binder::Column::Game.eq(game))
        .order_by_desc(binder::Column::UpdatedAt)
        .order_by_desc(binder::Column::Id)
        .all(db)
        .await?;
    binder_headers(db, &binders).await
}

/// Get binder
///
/// `GET /api/binders/{game}/{binder_id}` -> the full binder: header, summary and every filled
/// slot by position, each flagged when the collection doesn't cover it (linked binders).
/// `404` if the binder isn't the caller's.
#[utoipa::path(
    get,
    path = "/api/binders/{game}/{binder_id}",
    tag = "Binders",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("binder_id" = i32, Path, description = "Binder id"),
    ),
    responses(
        (status = 200, description = "The full binder: header, summary and every slot.", body = BinderDetail),
        (status = 401, description = "Missing or invalid API key."),
        (status = 404, description = "Unknown game, or the binder is not the caller's."),
    ),
)]
pub async fn get_binder(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path((game, binder_id)): Path<(String, i32)>,
) -> Result<Json<BinderDetail>, AppError> {
    require_game(&game)?;
    let binder = load_binder(&state.db, user.id, &game, binder_id).await?;
    let handle = crate::auth::username::handle_of(&user);
    Ok(Json(
        binder_detail(&state.db, &binder, handle, BinderViewer::Owner).await?,
    ))
}

/// Shape binder rows into their list headers: copy counts, value and previews, aggregated in
/// SQL so a list never reads every slot — the counts one `GROUP BY binder_id`, the value one
/// `GROUP BY (binder, card, finish, prices)` folded through [`Valuation`] with the group's
/// copy count (duplicates collapse; an orphaned slot joins no card and values nothing), and
/// the preview per non-empty binder: its filled cover pockets in cover order (`position` in
/// `-cover_slots..=-1`, `ORDER BY position DESC LIMIT` [`MAX_BINDER_COVER_SLOTS`] — only read
/// when the binder has a cover), else the lowest [`BINDER_PREVIEW_CARDS`] catalog-resolved page
/// slots (`position >= 0 ORDER BY position LIMIT n`) — both on the `(binder_id, position)`
/// index, orphans skipped as the detail's `card: null` slots are never previewed. Every
/// surface returning a `Binder` goes through here.
pub(crate) async fn binder_headers<C: ConnectionTrait>(
    db: &C,
    binders: &[binder::Model],
) -> Result<Vec<BinderResponse>, AppError> {
    if binders.is_empty() {
        return Ok(Vec::new());
    }
    let ids: Vec<i32> = binders.iter().map(|b| b.id).collect();

    // Copies per binder — every slot, an orphaned one included.
    let counts: HashMap<i32, i64> = BinderCard::find()
        .select_only()
        .column(binder_card::Column::BinderId)
        .column_as(Expr::cust("COUNT(*)"), "copies")
        .filter(binder_card::Column::BinderId.is_in(ids.iter().copied()))
        .group_by(binder_card::Column::BinderId)
        .into_tuple::<(i32, i64)>()
        .all(db)
        .await?
        .into_iter()
        .collect();

    // Value: one row per `(binder, card, finish)` with its copy count and the card's prices
    // (grouped on too, so the select is valid on Postgres). Inner join: an orphan values
    // nothing, exactly as the detail.
    type ValueRow = (i32, bool, i64, Option<String>, Option<String>);
    let value_rows: Vec<ValueRow> = BinderCard::find()
        .select_only()
        .column(binder_card::Column::BinderId)
        .column(binder_card::Column::Foil)
        .column_as(Expr::cust("COUNT(*)"), "copies")
        .column(card::Column::PriceUsd)
        .column(card::Column::PriceUsdFoil)
        .join(JoinType::InnerJoin, binder_card::Relation::Card.def())
        .filter(binder_card::Column::BinderId.is_in(ids.iter().copied()))
        .group_by(binder_card::Column::BinderId)
        .group_by(binder_card::Column::CardId)
        .group_by(binder_card::Column::Foil)
        .group_by(card::Column::PriceUsd)
        .group_by(card::Column::PriceUsdFoil)
        .into_tuple()
        .all(db)
        .await?;
    let mut values: HashMap<i32, Valuation> = HashMap::new();
    for (binder_id, foil, copies, usd, usd_foil) in value_rows {
        // ≤ MAX_BINDER_SLOTS copies per binder, so the narrowing never saturates.
        let copies = i32::try_from(copies).unwrap_or(i32::MAX);
        let (regular, foiled) = if foil { (0, copies) } else { (copies, 0) };
        values.entry(binder_id).or_default().add(
            usd.as_deref(),
            regular,
            usd_foil.as_deref(),
            foiled,
        );
    }

    // Preview: the filled cover pockets when there are any, else the lowest catalog-resolved
    // page slots — one or two small indexed queries per non-empty binder (≤
    // MAX_BINDERS_PER_GAME per game; the cover one only for a binder with a cover).
    let mut previews: HashMap<i32, Vec<BinderPreviewCard>> = HashMap::new();
    for binder in binders.iter().filter(|b| counts.contains_key(&b.id)) {
        let binder_id = binder.id;
        let mut rows: Vec<(binder_card::Model, Option<card::Model>)> = Vec::new();
        if binder.cover_slots > 0 {
            // Cover order is -1, -2, …: descending position.
            rows = BinderCard::find()
                .find_also_related(Card)
                .filter(binder_card::Column::BinderId.eq(binder_id))
                .filter(binder_card::Column::Position.lt(0))
                .filter(binder_card::Column::Position.gte(-binder.cover_slots))
                .filter(card::Column::Id.is_not_null())
                .order_by_desc(binder_card::Column::Position)
                .limit(MAX_BINDER_COVER_SLOTS as u64)
                .all(db)
                .await?;
        }
        if rows.is_empty() {
            rows = BinderCard::find()
                .find_also_related(Card)
                .filter(binder_card::Column::BinderId.eq(binder_id))
                .filter(binder_card::Column::Position.gte(0))
                .filter(card::Column::Id.is_not_null())
                .order_by_asc(binder_card::Column::Position)
                .limit(BINDER_PREVIEW_CARDS as u64)
                .all(db)
                .await?;
        }
        previews.insert(
            binder_id,
            rows.into_iter()
                .filter_map(|(slot, card)| {
                    card.map(|c| BinderPreviewCard {
                        position: slot.position,
                        foil: slot.foil,
                        card: CardResponse::from(c),
                    })
                })
                .collect(),
        );
    }

    Ok(binders
        .iter()
        .map(|b| BinderResponse {
            id: b.id,
            game: b.game.clone(),
            name: b.name.clone(),
            description: b.description.clone(),
            color: b.color.clone(),
            rows: b.rows,
            cols: b.cols,
            cover_slots: b.cover_slots,
            linked: b.linked,
            is_public: b.is_public,
            card_count: counts.get(&b.id).copied().unwrap_or(0),
            value_usd: values.get(&b.id).and_then(Valuation::total_usd),
            preview: previews.remove(&b.id).unwrap_or_default(),
            created_at: b.created_at,
            updated_at: b.updated_at,
        })
        .collect())
}

/// Build the full [`BinderDetail`]: every slot by position (an orphaned slot with `card:
/// null`), the summary, and — for the owner of a linked binder — the per-slot
/// `missing_from_collection` flags, judged across all the owner's linked binders by
/// [`missing_slot_ids`]. A public view reads no collection data at all.
pub(crate) async fn binder_detail<C: ConnectionTrait>(
    db: &C,
    binder: &binder::Model,
    handle: Option<String>,
    viewer: BinderViewer,
) -> Result<BinderDetail, AppError> {
    Ok(binder_detail_with_orphans(db, binder, handle, viewer)
        .await?
        .0)
}

/// What [`binder_detail`] left off its wire shape because the card is gone: counted from the
/// very rows the detail read, so an in-process reader (the MCP `get_binder`) never pairs the
/// detail with a second, later snapshot.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct BinderOrphans {
    /// Reservations whose card left the catalog (left out of `reserved`; always 0 for a
    /// public view, which reads no reservations).
    pub reserved: u64,
}

/// [`binder_detail`] plus the [`BinderOrphans`] counted from the same reads. An orphaned slot
/// needs no count here: it stays in `slots` with `card: null`.
pub(crate) async fn binder_detail_with_orphans<C: ConnectionTrait>(
    db: &C,
    binder: &binder::Model,
    handle: Option<String>,
    viewer: BinderViewer,
) -> Result<(BinderDetail, BinderOrphans), AppError> {
    let rows: Vec<(binder_card::Model, Option<card::Model>)> = BinderCard::find()
        .find_also_related(Card)
        .filter(binder_card::Column::BinderId.eq(binder.id))
        .order_by_asc(binder_card::Column::Position)
        .all(db)
        .await?;

    // The uncovered slots, owner + linked only.
    let missing: Option<HashSet<i32>> = match (viewer, binder.linked) {
        (BinderViewer::Public, _) => None,
        (BinderViewer::Owner, false) => Some(HashSet::new()),
        (BinderViewer::Owner, true) => {
            let card_ids: Vec<i32> = rows
                .iter()
                .map(|(slot, _)| slot.card_id)
                .collect::<HashSet<i32>>()
                .into_iter()
                .collect();
            let allocated = allocated_rows(db, binder.user_id, &binder.game, &card_ids).await?;
            let owned = owned_counts(db, binder.user_id, &binder.game, &card_ids).await?;
            Some(missing_slot_ids(&allocated, &owned))
        }
    };

    let mut value = Valuation::default();
    let mut unpriced_count = 0i64;
    let mut missing_count = 0i64;
    let slots: Vec<BinderSlot> = rows
        .into_iter()
        .map(|(slot, card)| {
            let price = card.as_ref().and_then(|c| {
                let price = if slot.foil {
                    c.price_usd_foil.as_deref()
                } else {
                    c.price_usd.as_deref()
                };
                price_cents(price).map(format_cents)
            });
            match &price {
                Some(p) => {
                    let (regular, foiled) = if slot.foil { (0, 1) } else { (1, 0) };
                    let (usd, usd_foil) = if slot.foil {
                        (None, Some(p.as_str()))
                    } else {
                        (Some(p.as_str()), None)
                    };
                    value.add(usd, regular, usd_foil, foiled);
                }
                None => unpriced_count += 1,
            }
            let missing_from_collection = missing.as_ref().map(|set| set.contains(&slot.id));
            if missing_from_collection == Some(true) {
                missing_count += 1;
            }
            BinderSlot {
                position: slot.position,
                foil: slot.foil,
                card: card.map(CardResponse::from),
                price_usd: price,
                missing_from_collection,
            }
        })
        .collect();

    // The owner's reserved slots (never public: in a linked binder a gap says what the
    // owner lacks). An orphaned reservation — its card gone — is left out. Each carries the
    // copy the fill route's own planner would place there (`fill_copy`), run unlocked (linked
    // + any gap only).
    let mut orphans = BinderOrphans::default();
    let (reserved, fillable_count, gaps) = match viewer {
        BinderViewer::Public => (Vec::new(), None, None),
        BinderViewer::Owner => {
            let rows = reserved_with_cards(db, binder.id).await?;
            orphans.reserved = rows.iter().filter(|(_, card)| card.is_none()).count() as u64;
            let mut copies = fill_copies(db, binder, &rows).await?;
            // What the listed gaps are worth, valued from the very rows `reserved` lists — so
            // it agrees with `reserved_count` (an orphan is in neither).
            let mut gaps = GapValue::default();
            let reserved: Vec<BinderReservedSlot> = rows
                .into_iter()
                .filter_map(|(slot, card)| {
                    card.map(|c| {
                        gaps.add(&c);
                        BinderReservedSlot {
                            position: slot.position,
                            card: CardResponse::from(c),
                            fill_copy: copies.remove(&slot.position),
                        }
                    })
                })
                .collect();
            let fillable = reserved.iter().filter(|r| r.fill_copy.is_some()).count();
            (
                reserved,
                Some(i64::try_from(fillable).unwrap_or(i64::MAX)),
                Some(gaps),
            )
        }
    };
    let reserved_count = match viewer {
        BinderViewer::Public => None,
        BinderViewer::Owner => Some(i64::try_from(reserved.len()).unwrap_or(i64::MAX)),
    };

    let detail = BinderDetail {
        id: binder.id,
        game: binder.game.clone(),
        name: binder.name.clone(),
        description: binder.description.clone(),
        color: binder.color.clone(),
        rows: binder.rows,
        cols: binder.cols,
        cover_slots: binder.cover_slots,
        linked: binder.linked,
        is_public: binder.is_public,
        handle,
        summary: BinderSummary {
            card_count: i64::try_from(slots.len()).unwrap_or(i64::MAX),
            value_usd: value.total_usd(),
            unpriced_count,
            missing_count: missing.as_ref().map(|_| missing_count),
            reserved_count,
            reserved_value_usd: gaps.as_ref().and_then(|g| g.cents.map(format_cents)),
            reserved_unpriced_count: gaps.as_ref().map(|g| g.unpriced),
            fillable_count,
        },
        slots,
        reserved,
        created_at: binder.created_at,
        updated_at: binder.updated_at,
    };
    Ok((detail, orphans))
}

/// The value of a binder's listed gaps: one copy of each, at its card's cheapest non-etched
/// finish ([`cheapest_single_cents`], the rule "what a set lacks" values by — etched ignored),
/// summed in integer cents, with the unpriced gaps counted. `cents` stays `None` until a gap
/// is priced, so an all-unpriced (or gap-less) binder reports `null`, never `"0.00"`.
#[derive(Debug, Default)]
struct GapValue {
    cents: Option<i128>,
    unpriced: i64,
}

impl GapValue {
    fn add(&mut self, card: &card::Model) {
        match cheapest_single_cents(card.price_usd.as_deref(), card.price_usd_foil.as_deref()) {
            Some(c) => self.cents = Some(self.cents.unwrap_or(0) + c),
            None => self.unpriced += 1,
        }
    }
}
