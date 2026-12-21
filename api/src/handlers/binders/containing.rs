//! The card page's "in your binders" lookup: which of the caller's binders for a game hold
//! this exact printing, with the copies split by finish and the slots they sit in (so the UI
//! can say "page 3" — `position / (rows * cols)` — or "cover pocket 2" for a negative
//! position; a cover copy is a full copy, listed like any other).
//!
//! Matched by **printing** (the card id on screen), not gameplay identity as the deck lookup
//! does: a binder slot is a physical copy, and the question is where *that* copy is. The one
//! core ([`binders_containing_for`]) takes the match as a parameter: the MCP
//! `find_binders_with_card` asks for any printing (its card id is usually the newest printing
//! of a name), the route always for the exact one. Reads
//! only (`AuthUser`), no-store. A slot has no `user_id`, so the scan joins from the caller's
//! own binders.

use std::collections::HashMap;

use axum::{Json, extract::State};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder, QuerySelect};

use crate::auth::extractor::AuthUser;
use crate::entities::prelude::{Binder, BinderCard};
use crate::entities::{binder, binder_card, card};
use crate::error::AppError;
use crate::extract::Path;
use crate::handlers::shared::{DataBody, identity_printing_ids, load_card, require_game};
use crate::state::AppState;

use super::CardBinderRef;

/// List the caller's binders holding a card
///
/// `GET /api/binders/{game}/containing/{id}` -> the caller's binders holding this exact
/// printing, most recently updated first, each with its regular and foil copies and their
/// slots. Empty `{ "data": [] }` when none does. `404` for an unknown game/card.
#[utoipa::path(
    get,
    path = "/api/binders/{game}/containing/{id}",
    tag = "Binders",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("id" = String, Path, description = "External card id"),
    ),
    responses(
        (status = 200, description = "The caller's binders holding the printing, most recently updated first.", body = DataBody<Vec<CardBinderRef>>),
        (status = 401, description = "Missing or invalid API key."),
        (status = 404, description = "Unknown game or card."),
    ),
)]
pub async fn binders_containing_card(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path((game, id)): Path<(String, String)>,
) -> Result<Json<DataBody<Vec<CardBinderRef>>>, AppError> {
    require_game(&game)?;
    let card = load_card(&state, &game, &id).await?;
    let found =
        binders_containing_for(&state, user.id, &game, &card, BinderCardMatch::Printing).await?;
    let data = found
        .into_iter()
        .map(|BinderWithCard { binder: b, slots }| {
            let foil_quantity = slots.iter().filter(|slot| slot.foil).count();
            CardBinderRef {
                binder_id: b.id,
                name: b.name,
                color: b.color,
                rows: b.rows,
                cols: b.cols,
                cover_slots: b.cover_slots,
                linked: b.linked,
                is_public: b.is_public,
                quantity: i64::try_from(slots.len() - foil_quantity).unwrap_or(i64::MAX),
                foil_quantity: i64::try_from(foil_quantity).unwrap_or(i64::MAX),
                positions: slots.into_iter().map(|slot| slot.position).collect(),
            }
        })
        .collect();
    Ok(Json(DataBody { data }))
}

/// Which copies [`binders_containing_for`] looks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BinderCardMatch {
    /// The exact printing — the card page's question ("where is *this* copy?"), the REST route.
    Printing,
    /// Any printing of the card (gameplay identity, `identity_printing_ids` — the deck
    /// lookup's rule): the MCP `find_binders_with_card`, whose card id is often just the
    /// newest printing of a name.
    AnyPrinting,
}

/// One of the caller's binders holding the card: the binder row and every matching slot.
#[derive(Debug)]
pub(crate) struct BinderWithCard {
    pub binder: binder::Model,
    /// The matching copies, ascending position.
    pub slots: Vec<HeldSlot>,
}

/// One matching copy: its printing (internal card id), slot and finish.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct HeldSlot {
    pub card_id: i32,
    pub position: i32,
    pub foil: bool,
}

/// The body of [`binders_containing_card`] with its match mode, for an in-process caller too:
/// the caller's binders of `game` holding `card` (by `matching`), most recently updated first,
/// each with its matching slots. Bounded by the caller's own binders (≤
/// `MAX_BINDERS_PER_GAME`): the printings are resolved first (one indexed read for
/// [`BinderCardMatch::AnyPrinting`]), then one `binder_id IN … AND card_id IN …` read on the
/// slots — no per-binder or per-row query.
pub(crate) async fn binders_containing_for(
    state: &AppState,
    user_id: i32,
    game: &str,
    card: &card::Model,
    matching: BinderCardMatch,
) -> Result<Vec<BinderWithCard>, AppError> {
    let binders: Vec<binder::Model> = Binder::find()
        .filter(binder::Column::UserId.eq(user_id))
        .filter(binder::Column::Game.eq(game))
        .order_by_desc(binder::Column::UpdatedAt)
        .order_by_desc(binder::Column::Id)
        .all(&state.db)
        .await?;
    if binders.is_empty() {
        return Ok(Vec::new());
    }
    let printing_ids = match matching {
        BinderCardMatch::Printing => vec![card.id],
        BinderCardMatch::AnyPrinting => identity_printing_ids(state, card).await?,
    };

    let slots: Vec<(i32, i32, i32, bool)> = BinderCard::find()
        .select_only()
        .column(binder_card::Column::BinderId)
        .column(binder_card::Column::CardId)
        .column(binder_card::Column::Position)
        .column(binder_card::Column::Foil)
        .filter(binder_card::Column::CardId.is_in(printing_ids))
        .filter(binder_card::Column::BinderId.is_in(binders.iter().map(|b| b.id)))
        .order_by_asc(binder_card::Column::Position)
        .into_tuple()
        .all(&state.db)
        .await?;

    let mut by_binder: HashMap<i32, Vec<HeldSlot>> = HashMap::new();
    for (binder_id, card_id, position, foil) in slots {
        by_binder.entry(binder_id).or_default().push(HeldSlot {
            card_id,
            position,
            foil,
        });
    }
    Ok(binders
        .into_iter()
        .filter_map(|binder| {
            by_binder
                .remove(&binder.id)
                .map(|slots| BinderWithCard { binder, slots })
        })
        .collect())
}
