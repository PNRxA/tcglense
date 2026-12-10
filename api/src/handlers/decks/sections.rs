//! Deck-section endpoints: add / rename / reposition / delete / reorder the sections
//! (categories) within a deck, and move cards out of a deleted section. Writes take
//! [`WritableUser`].
//!
//! Each handler is a thin wrapper over an in-process core ([`create_section_in`],
//! [`update_section_in`], [`delete_section_in`], [`reorder_sections_in`]) that the MCP deck
//! tools share; every core takes a deck the caller has already proved is theirs
//! ([`load_deck`]).

use std::collections::HashMap;

use axum::{Json, extract::State, http::StatusCode};
use chrono::Utc;
use sea_orm::sea_query::Expr;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, EntityTrait, PaginatorTrait, QueryFilter,
    QueryOrder, Set, TransactionTrait,
};

use crate::auth::extractor::WritableUser;
use crate::entities::collection_item::MAX_CARD_QUANTITY;
use crate::entities::prelude::{DeckCard, DeckSection};
use crate::entities::{deck, deck_card, deck_section};
use crate::error::AppError;
use crate::extract::{JsonBody, Path};
use crate::handlers::shared::{DataBody, require_game};
use crate::state::AppState;

use super::{
    CreateSectionRequest, DeckSectionResponse, MAX_SECTION_NAME, MAX_SECTIONS_PER_DECK,
    ReorderSectionsRequest, UpdateSectionRequest, load_deck, load_section, load_section_on,
    touch_deck, validate_name,
};

/// Create deck section
///
/// `POST /api/decks/{game}/{deck_id}/sections` -> add a custom section (appended after the
/// last one). Set `is_maybeboard` to file it outside the deck proper. `422` for a
/// blank/oversized name or over the per-deck cap; `409` if the deck already has a section
/// with that name.
#[utoipa::path(
    post,
    path = "/api/decks/{game}/{deck_id}/sections",
    tag = "Decks",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("deck_id" = i32, Path, description = "Deck id"),
    ),
    request_body = CreateSectionRequest,
    responses(
        (status = 200, description = "The newly created section (appended last).", body = DeckSectionResponse),
        (status = 401, description = "Missing or invalid API key."),
        (status = 403, description = "API key is read-only."),
        (status = 404, description = "Unknown game, or the deck is not the caller's."),
        (status = 409, description = "The deck already has a section with that name."),
        (status = 422, description = "Blank/oversized name, or over the per-deck section cap."),
    ),
)]
pub async fn create_section(
    State(state): State<AppState>,
    WritableUser(user): WritableUser,
    Path((game, deck_id)): Path<(String, i32)>,
    JsonBody(payload): JsonBody<CreateSectionRequest>,
) -> Result<Json<DeckSectionResponse>, AppError> {
    require_game(&game)?;
    let deck = load_deck(&state, user.id, &game, deck_id).await?;
    let section = create_section_in(&state, &deck, &payload.name, payload.is_maybeboard).await?;
    Ok(Json(DeckSectionResponse::from(section)))
}

/// Append a section named `name` to `deck`: validate the name, enforce the per-deck section
/// cap and per-deck name uniqueness (`409` on a clash), place it after the current last
/// section, and bump the deck's `updated_at`. Returns the new section row.
///
/// The core behind [`create_section`], shared with the MCP deck-card tools, which create a
/// named target section that doesn't exist yet through exactly this path. The caller has
/// already proved the deck is theirs ([`load_deck`]).
pub(crate) async fn create_section_in(
    state: &AppState,
    deck: &deck::Model,
    name: &str,
    is_maybeboard: bool,
) -> Result<deck_section::Model, AppError> {
    create_section_on(&state.db, deck, name, is_maybeboard).await
}

/// [`create_section_in`] on any connection — a transaction's included (an MCP preview,
/// `mcp::tools::preview`, creates the section inside the transaction it then rolls back).
pub(crate) async fn create_section_on<C: ConnectionTrait>(
    db: &C,
    deck: &deck::Model,
    name: &str,
    is_maybeboard: bool,
) -> Result<deck_section::Model, AppError> {
    let name = validate_name(name, "name", MAX_SECTION_NAME)?;

    let count = DeckSection::find()
        .filter(deck_section::Column::DeckId.eq(deck.id))
        .count(db)
        .await?;
    if count >= MAX_SECTIONS_PER_DECK {
        return Err(section_cap_error());
    }
    ensure_unique_name(db, deck.id, &name, None).await?;

    // Append after the current last section.
    let last = DeckSection::find()
        .filter(deck_section::Column::DeckId.eq(deck.id))
        .order_by_desc(deck_section::Column::Position)
        .one(db)
        .await?;
    // Saturating: REST's update stores any i32, so the last position can be `i32::MAX`.
    let position = last.map(|s| s.position.saturating_add(1)).unwrap_or(0);

    let now = Utc::now();
    let section = deck_section::ActiveModel {
        deck_id: Set(deck.id),
        name: Set(name),
        position: Set(position),
        is_maybeboard: Set(is_maybeboard),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(db)
    .await?;
    touch_deck(db, deck.id, now).await?;

    Ok(section)
}

/// The `422` for a section past [`MAX_SECTIONS_PER_DECK`] — one wording, which the MCP
/// section tools also answer when they refuse a call up front (before the automatic snapshot
/// a real edit takes first).
pub(crate) fn section_cap_error() -> AppError {
    AppError::Validation(format!(
        "a deck can have at most {MAX_SECTIONS_PER_DECK} sections"
    ))
}

/// The `409` for deleting a deck's only section (a deck keeps at least one) — shared with the
/// MCP `delete_deck_section` tool's up-front check, like [`section_cap_error`].
pub(crate) fn last_section_error() -> AppError {
    AppError::Conflict("a deck must have at least one section".to_string())
}

/// Update deck section
///
/// `PUT /api/decks/{game}/{deck_id}/sections/{section_id}` -> rename, reposition, and/or
/// flip the section's maybeboard flag (each field optional). A rename collides-checks like
/// [`create_section`]; flipping `is_maybeboard` moves the section's cards in or out of the
/// deck's own totals without touching the cards themselves.
#[utoipa::path(
    put,
    path = "/api/decks/{game}/{deck_id}/sections/{section_id}",
    tag = "Decks",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("deck_id" = i32, Path, description = "Deck id"),
        ("section_id" = i32, Path, description = "Section id"),
    ),
    request_body = UpdateSectionRequest,
    responses(
        (status = 200, description = "The updated section.", body = DeckSectionResponse),
        (status = 401, description = "Missing or invalid API key."),
        (status = 403, description = "API key is read-only."),
        (status = 404, description = "Unknown game, the deck is not the caller's, or the section is not the deck's."),
        (status = 409, description = "Renaming to a name another section in the deck already has."),
        (status = 422, description = "Blank/oversized name."),
    ),
)]
pub async fn update_section(
    State(state): State<AppState>,
    WritableUser(user): WritableUser,
    Path((game, deck_id, section_id)): Path<(String, i32, i32)>,
    JsonBody(payload): JsonBody<UpdateSectionRequest>,
) -> Result<Json<DeckSectionResponse>, AppError> {
    require_game(&game)?;
    let deck = load_deck(&state, user.id, &game, deck_id).await?;
    let updated = update_section_in(&state, &deck, section_id, payload).await?;
    Ok(Json(DeckSectionResponse::from(updated)))
}

/// Apply an [`UpdateSectionRequest`] to `deck`'s section `section_id` — each field optional:
/// rename (`422` blank/oversized, `409` when another section of the deck has the name),
/// set `position` (stored as given; no other section moves), and/or set `is_maybeboard`
/// (which moves the section's cards in or out of the deck proper without touching them) —
/// then bump the section's and the deck's `updated_at`. `404` ("section not found") when the
/// section isn't this deck's, checked first. Returns the updated section row.
///
/// The core behind [`update_section`]. The caller has already proved the deck is theirs.
pub(crate) async fn update_section_in(
    state: &AppState,
    deck: &deck::Model,
    section_id: i32,
    request: UpdateSectionRequest,
) -> Result<deck_section::Model, AppError> {
    let section = load_section(state, deck.id, section_id).await?;

    let mut active: deck_section::ActiveModel = section.into();
    if let Some(raw_name) = request.name {
        let name = validate_name(&raw_name, "name", MAX_SECTION_NAME)?;
        ensure_unique_name(&state.db, deck.id, &name, Some(section_id)).await?;
        active.name = Set(name);
    }
    if let Some(position) = request.position {
        active.position = Set(position);
    }
    // Flipping the maybeboard flag moves the whole section in or out of the deck proper
    // (issue #570) — no card rows change, only what the summaries and analytics count.
    if let Some(is_maybeboard) = request.is_maybeboard {
        active.is_maybeboard = Set(is_maybeboard);
    }
    let now = Utc::now();
    active.updated_at = Set(now);
    let updated = active.update(&state.db).await?;
    touch_deck(&state.db, deck.id, now).await?;

    Ok(updated)
}

/// Delete deck section
///
/// `DELETE /api/decks/{game}/{deck_id}/sections/{section_id}` -> delete a section, moving
/// its cards to the deck's first remaining section (merging counts on a collision). `409`
/// if it's the deck's only section (a deck must keep at least one).
#[utoipa::path(
    delete,
    path = "/api/decks/{game}/{deck_id}/sections/{section_id}",
    tag = "Decks",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("deck_id" = i32, Path, description = "Deck id"),
        ("section_id" = i32, Path, description = "Section id"),
    ),
    responses(
        (status = 204, description = "The section was deleted (its cards moved to the first remaining section)."),
        (status = 401, description = "Missing or invalid API key."),
        (status = 403, description = "API key is read-only."),
        (status = 404, description = "Unknown game, the deck is not the caller's, or the section is not the deck's."),
        (status = 409, description = "Deleting the deck's only section (a deck must keep at least one)."),
    ),
)]
pub async fn delete_section(
    State(state): State<AppState>,
    WritableUser(user): WritableUser,
    Path((game, deck_id, section_id)): Path<(String, i32, i32)>,
) -> Result<StatusCode, AppError> {
    require_game(&game)?;
    let deck = load_deck(&state, user.id, &game, deck_id).await?;
    delete_section_in(&state, &deck, section_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Delete `deck`'s section `section_id`, re-filing its cards into the **fallback** section —
/// the deck's lowest-`position` other section (ties broken by lowest id), whatever its name
/// or maybeboard flag — and merging onto a row the fallback already holds for the same
/// printing (both counts summed, each capped at [`MAX_CARD_QUANTITY`]). `404` ("section not
/// found") when the section isn't this deck's; `409` when it is the deck's only section (a
/// deck keeps at least one). The re-file, the delete and the deck's `updated_at` bump are one
/// transaction.
///
/// The core behind [`delete_section`]. The caller has already proved the deck is theirs.
pub(crate) async fn delete_section_in(
    state: &AppState,
    deck: &deck::Model,
    section_id: i32,
) -> Result<(), AppError> {
    delete_section_on(&state.db, deck, section_id).await
}

/// [`delete_section_in`] on any connection (a transaction's included — its own transaction
/// is then a savepoint, so an MCP preview runs the real delete and rolls it back).
pub(crate) async fn delete_section_on<C: ConnectionTrait + TransactionTrait>(
    db: &C,
    deck: &deck::Model,
    section_id: i32,
) -> Result<(), AppError> {
    let section = load_section_on(db, deck.id, section_id).await?;

    // The fallback the cards move to: the deck's lowest-position OTHER section.
    let fallback = DeckSection::find()
        .filter(deck_section::Column::DeckId.eq(deck.id))
        .filter(deck_section::Column::Id.ne(section.id))
        .order_by_asc(deck_section::Column::Position)
        .order_by_asc(deck_section::Column::Id)
        .one(db)
        .await?
        .ok_or_else(last_section_error)?;

    let now = Utc::now();
    // All of the reassign + delete runs in one transaction so a mid-way failure can't leave
    // the deck half-migrated (some cards re-filed, some stranded, the section still present).
    let txn = db.begin().await?;

    let cards = DeckCard::find()
        .filter(deck_card::Column::DeckId.eq(deck.id))
        .filter(deck_card::Column::SectionId.eq(section.id))
        .all(&txn)
        .await?;
    // Cards already in the fallback, keyed by card id: a moved card must MERGE onto these
    // rather than collide on the (deck, card, section) unique index.
    let fallback_cards: HashMap<i32, deck_card::Model> = DeckCard::find()
        .filter(deck_card::Column::DeckId.eq(deck.id))
        .filter(deck_card::Column::SectionId.eq(fallback.id))
        .all(&txn)
        .await?
        .into_iter()
        .map(|c| (c.card_id, c))
        .collect();

    // The colliding minority (also in the fallback) merges one row at a time below; the
    // non-colliding majority re-files in ONE bulk UPDATE rather than a round-trip per card.
    let colliding: Vec<i32> = cards
        .iter()
        .map(|c| c.card_id)
        .filter(|id| fallback_cards.contains_key(id))
        .collect();
    let mut bulk = DeckCard::update_many()
        .col_expr(deck_card::Column::SectionId, Expr::value(fallback.id))
        .col_expr(deck_card::Column::UpdatedAt, Expr::value(now))
        .filter(deck_card::Column::DeckId.eq(deck.id))
        .filter(deck_card::Column::SectionId.eq(section.id));
    if !colliding.is_empty() {
        bulk = bulk.filter(deck_card::Column::CardId.is_not_in(colliding.iter().copied()));
    }
    bulk.exec(&txn).await?;

    for card in &cards {
        if let Some(target) = fallback_cards.get(&card.card_id) {
            let mut active: deck_card::ActiveModel = target.clone().into();
            active.quantity = Set((target.quantity + card.quantity).min(MAX_CARD_QUANTITY));
            active.foil_quantity =
                Set((target.foil_quantity + card.foil_quantity).min(MAX_CARD_QUANTITY));
            active.updated_at = Set(now);
            active.update(&txn).await?;
            DeckCard::delete_by_id(card.id).exec(&txn).await?;
        }
    }

    // The section is now empty, so this deletes nothing further via the card FK.
    DeckSection::delete_by_id(section.id).exec(&txn).await?;
    touch_deck(&txn, deck.id, now).await?;
    txn.commit().await?;

    Ok(())
}

/// Reorder deck sections
///
/// `PUT /api/decks/{game}/{deck_id}/sections/reorder` -> set the section order. The body
/// must list exactly the deck's section ids (any permutation); `422` otherwise. Returns the
/// sections in the new order.
#[utoipa::path(
    put,
    path = "/api/decks/{game}/{deck_id}/sections/reorder",
    tag = "Decks",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("deck_id" = i32, Path, description = "Deck id"),
    ),
    request_body = ReorderSectionsRequest,
    responses(
        (status = 200, description = "The deck's sections in the new order.", body = DataBody<Vec<DeckSectionResponse>>),
        (status = 401, description = "Missing or invalid API key."),
        (status = 403, description = "API key is read-only."),
        (status = 404, description = "Unknown game, or the deck is not the caller's."),
        (status = 422, description = "`section_ids` is not exactly the deck's sections."),
    ),
)]
pub async fn reorder_sections(
    State(state): State<AppState>,
    WritableUser(user): WritableUser,
    Path((game, deck_id)): Path<(String, i32)>,
    JsonBody(payload): JsonBody<ReorderSectionsRequest>,
) -> Result<Json<DataBody<Vec<DeckSectionResponse>>>, AppError> {
    require_game(&game)?;
    let deck = load_deck(&state, user.id, &game, deck_id).await?;
    let data = reorder_sections_in(&state, &deck, &payload.section_ids).await?;
    Ok(Json(DataBody { data }))
}

/// Set `deck`'s section order to `section_ids` (position = index) and bump each section's
/// and the deck's `updated_at`, in one transaction. `section_ids` must name **exactly** the
/// deck's sections, each once, in any order — anything else (a missing, foreign, unknown or
/// repeated id) is a `422` and nothing is written. Returns the sections in the new order.
///
/// The core behind [`reorder_sections`]. The caller has already proved the deck is theirs.
pub(crate) async fn reorder_sections_in(
    state: &AppState,
    deck: &deck::Model,
    section_ids: &[i32],
) -> Result<Vec<DeckSectionResponse>, AppError> {
    let sections = DeckSection::find()
        .filter(deck_section::Column::DeckId.eq(deck.id))
        .all(&state.db)
        .await?;
    let existing: std::collections::HashSet<i32> = sections.iter().map(|s| s.id).collect();
    let requested: std::collections::HashSet<i32> = section_ids.iter().copied().collect();
    if requested != existing || section_ids.len() != existing.len() {
        return Err(AppError::Validation(
            "section_ids must be exactly the deck's sections".to_string(),
        ));
    }

    let now = Utc::now();
    let mut by_id: HashMap<i32, deck_section::Model> =
        sections.into_iter().map(|s| (s.id, s)).collect();
    // One transaction so a partial reorder can't leave the deck's positions inconsistent
    // (a mid-loop failure would otherwise strand some sections at their new position and
    // others at the old).
    let txn = state.db.begin().await?;
    let mut ordered = Vec::with_capacity(section_ids.len());
    for (position, id) in section_ids.iter().enumerate() {
        // The check above proves every id is present exactly once, so this always finds
        // it; answering 500 (the uncommitted transaction rolls back on drop) keeps the
        // request path panic-free should that ever stop holding.
        let Some(section) = by_id.remove(id) else {
            return Err(AppError::Internal(format!(
                "section {id} vanished from the reorder set"
            )));
        };
        let mut active: deck_section::ActiveModel = section.into();
        active.position = Set(position as i32);
        active.updated_at = Set(now);
        ordered.push(DeckSectionResponse::from(active.update(&txn).await?));
    }
    touch_deck(&txn, deck.id, now).await?;
    txn.commit().await?;

    Ok(ordered)
}

/// 409 if another section in this deck already has `name` (excluding `exclude_id`), a clean
/// error ahead of the unique index.
async fn ensure_unique_name<C: ConnectionTrait>(
    db: &C,
    deck_id: i32,
    name: &str,
    exclude_id: Option<i32>,
) -> Result<(), AppError> {
    let existing = DeckSection::find()
        .filter(deck_section::Column::DeckId.eq(deck_id))
        .filter(deck_section::Column::Name.eq(name))
        .one(db)
        .await?;
    if let Some(s) = existing
        && Some(s.id) != exclude_id
    {
        return Err(AppError::Conflict(format!(
            "a section named \"{name}\" already exists"
        )));
    }
    Ok(())
}
