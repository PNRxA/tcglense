//! Binder reads: the list (headers with counts, value and a preview) and the full detail
//! (every slot + a summary), the latter parameterised by who is looking so the public mirror
//! shares it without ever reading the owner's collection.

use std::collections::{HashMap, HashSet};

use axum::{Json, extract::State};
use sea_orm::{
    ColumnTrait, ConnectionTrait, EntityTrait, JoinType, QueryFilter, QueryOrder, QuerySelect,
    RelationTrait,
};

use crate::auth::extractor::AuthUser;
use crate::entities::prelude::{Binder, BinderCard, Card};
use crate::entities::{binder, binder_card, card};
use crate::error::AppError;
use crate::extract::Path;
use crate::handlers::shared::valuation::{Valuation, format_cents, price_cents};
use crate::handlers::shared::{CardResponse, DataBody, require_game};
use crate::state::AppState;

use super::allocation::{allocated_rows, missing_slot_ids, owned_counts};
use super::{
    BINDER_PREVIEW_CARDS, BinderDetail, BinderPreviewCard, BinderResponse, BinderSlot,
    BinderSummary, load_binder,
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
    let binders = Binder::find()
        .filter(binder::Column::UserId.eq(user.id))
        .filter(binder::Column::Game.eq(&game))
        .order_by_desc(binder::Column::UpdatedAt)
        .order_by_desc(binder::Column::Id)
        .all(&state.db)
        .await?;
    let data = binder_headers(&state.db, &binders).await?;
    Ok(Json(DataBody { data }))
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

/// Shape binder rows into their list headers: copy counts, value and previews folded for the
/// whole list in two bounded queries (every slot of the listed binders, narrow columns; then
/// the preview cards by id). Every surface returning a `Binder` goes through here.
pub(crate) async fn binder_headers<C: ConnectionTrait>(
    db: &C,
    binders: &[binder::Model],
) -> Result<Vec<BinderResponse>, AppError> {
    if binders.is_empty() {
        return Ok(Vec::new());
    }
    let ids: Vec<i32> = binders.iter().map(|b| b.id).collect();
    // `(binder_id, position, foil, card_id, catalog id or NULL, usd, usd_foil)` — the catalog
    // side LEFT-joined so an orphaned slot still counts as a copy (and values nothing).
    type SlotRow = (
        i32,
        i32,
        bool,
        i32,
        Option<i32>,
        Option<String>,
        Option<String>,
    );
    let rows: Vec<SlotRow> = BinderCard::find()
        .select_only()
        .column(binder_card::Column::BinderId)
        .column(binder_card::Column::Position)
        .column(binder_card::Column::Foil)
        .column(binder_card::Column::CardId)
        .column_as(card::Column::Id, "catalog_id")
        .column(card::Column::PriceUsd)
        .column(card::Column::PriceUsdFoil)
        .join(JoinType::LeftJoin, binder_card::Relation::Card.def())
        .filter(binder_card::Column::BinderId.is_in(ids))
        .into_tuple()
        .all(db)
        .await?;

    struct Fold {
        count: i64,
        value: Valuation,
        // The lowest positions seen, with their card ids, kept sorted and capped.
        preview: Vec<(i32, bool, i32)>,
    }
    let mut folds: HashMap<i32, Fold> = HashMap::new();
    for (binder_id, position, foil, card_id, catalog_id, usd, usd_foil) in rows {
        let fold = folds.entry(binder_id).or_insert_with(|| Fold {
            count: 0,
            value: Valuation::default(),
            preview: Vec::new(),
        });
        fold.count += 1;
        if catalog_id.is_some() {
            let (regular, foiled) = if foil { (0, 1) } else { (1, 0) };
            fold.value
                .add(usd.as_deref(), regular, usd_foil.as_deref(), foiled);
            fold.preview.push((position, foil, card_id));
            fold.preview.sort_unstable_by_key(|(p, ..)| *p);
            fold.preview.truncate(BINDER_PREVIEW_CARDS);
        }
    }

    let preview_ids: Vec<i32> = folds
        .values()
        .flat_map(|f| f.preview.iter().map(|(_, _, id)| *id))
        .collect::<HashSet<i32>>()
        .into_iter()
        .collect();
    let cards: HashMap<i32, card::Model> = if preview_ids.is_empty() {
        HashMap::new()
    } else {
        Card::find()
            .filter(card::Column::Id.is_in(preview_ids))
            .all(db)
            .await?
            .into_iter()
            .map(|c| (c.id, c))
            .collect()
    };

    Ok(binders
        .iter()
        .map(|b| {
            let fold = folds.remove(&b.id);
            let (card_count, value_usd, preview) = match fold {
                Some(fold) => (
                    fold.count,
                    fold.value.total_usd(),
                    fold.preview
                        .into_iter()
                        .filter_map(|(position, foil, card_id)| {
                            cards.get(&card_id).map(|c| BinderPreviewCard {
                                position,
                                foil,
                                card: CardResponse::from(c.clone()),
                            })
                        })
                        .collect(),
                ),
                None => (0, None, Vec::new()),
            };
            BinderResponse {
                id: b.id,
                game: b.game.clone(),
                name: b.name.clone(),
                description: b.description.clone(),
                color: b.color.clone(),
                rows: b.rows,
                cols: b.cols,
                linked: b.linked,
                is_public: b.is_public,
                card_count,
                value_usd,
                preview,
                created_at: b.created_at,
                updated_at: b.updated_at,
            }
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

    Ok(BinderDetail {
        id: binder.id,
        game: binder.game.clone(),
        name: binder.name.clone(),
        description: binder.description.clone(),
        color: binder.color.clone(),
        rows: binder.rows,
        cols: binder.cols,
        linked: binder.linked,
        is_public: binder.is_public,
        handle,
        summary: BinderSummary {
            card_count: i64::try_from(slots.len()).unwrap_or(i64::MAX),
            value_usd: value.total_usd(),
            unpriced_count,
            missing_count: missing.as_ref().map(|_| missing_count),
        },
        slots,
        created_at: binder.created_at,
        updated_at: binder.updated_at,
    })
}
