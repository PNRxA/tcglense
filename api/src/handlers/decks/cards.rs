//! Deck-card endpoints: set a card's absolute counts within a section (both zero removes
//! it), and move a card between sections (merging on a collision). Writes take
//! [`WritableUser`]; card ids in the path are the external id, resolved to the internal
//! `cards.id` on write.
//!
//! Also the in-process deck-card cores the MCP deck tools share: the move's transactional
//! body ([`move_deck_card_between`]), the printing swap's ([`change_deck_card_printing_in`])
//! and the batched, signed-delta [`adjust_deck_cards`].

use axum::{Json, extract::State};
use chrono::Utc;
use sea_orm::sea_query::OnConflict;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter, Set, TransactionTrait,
};

use crate::auth::extractor::WritableUser;
use crate::entities::collection_item::MAX_CARD_QUANTITY;
use crate::entities::prelude::DeckCard;
use crate::entities::{card, deck, deck_card};
use crate::error::AppError;
use crate::extract::{JsonBody, Path};
use crate::handlers::shared::{
    CollectionQuantities, load_card, require_game, require_same_card, validate_quantity,
};
use crate::state::AppState;

use super::{
    ChangeDeckCardPrintingRequest, MoveDeckCardRequest, SetDeckCardRequest, load_deck,
    load_section, touch_deck,
};

/// Set deck card
///
/// `PUT /api/decks/{game}/{deck_id}/cards/{id}` -> set the absolute counts for a card in
/// one of the deck's sections (not a delta). Both zero removes it from that section.
/// `404` for an unknown deck/section/card, `422` for a negative/oversized count.
#[utoipa::path(
    put,
    path = "/api/decks/{game}/{deck_id}/cards/{id}",
    tag = "Decks",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("deck_id" = i32, Path, description = "Deck id"),
        ("id" = String, Path, description = "External card id"),
    ),
    request_body = SetDeckCardRequest,
    responses(
        (status = 200, description = "The resulting counts for the card in that section (both zero removes it).", body = CollectionQuantities),
        (status = 401, description = "Missing or invalid API key."),
        (status = 403, description = "API key is read-only."),
        (status = 404, description = "Unknown game, deck, section, or card."),
        (status = 422, description = "A negative or oversized count."),
    ),
)]
pub async fn set_deck_card(
    State(state): State<AppState>,
    WritableUser(user): WritableUser,
    Path((game, deck_id, id)): Path<(String, i32, String)>,
    JsonBody(payload): JsonBody<SetDeckCardRequest>,
) -> Result<Json<CollectionQuantities>, AppError> {
    require_game(&game)?;
    let deck = load_deck(&state, user.id, &game, deck_id).await?;
    let quantity = validate_quantity(payload.quantity, "quantity")?;
    let foil_quantity = validate_quantity(payload.foil_quantity, "foil_quantity")?;
    // Prove the section is this deck's, and the card exists, before writing.
    let section = load_section(&state, deck.id, payload.section_id).await?;
    let card = load_card(&state, &game, &id).await?;

    // Serialize every mutation of this deck's card rows through the parent deck row.
    // This prevents a printing merge racing an absolute-count set on Postgres, while
    // also taking SQLite's single-writer lock before any card-row write.
    let txn = state.db.begin().await?;
    let now = Utc::now();
    touch_deck(&txn, deck.id, now).await?;
    if quantity == 0 && foil_quantity == 0 {
        DeckCard::delete_many()
            .filter(deck_card::Column::DeckId.eq(deck.id))
            .filter(deck_card::Column::CardId.eq(card.id))
            .filter(deck_card::Column::SectionId.eq(section.id))
            .exec(&txn)
            .await?;
        txn.commit().await?;
        return Ok(Json(CollectionQuantities {
            quantity: 0,
            foil_quantity: 0,
        }));
    }

    let active = deck_card::ActiveModel {
        deck_id: Set(deck.id),
        section_id: Set(section.id),
        card_id: Set(card.id),
        quantity: Set(quantity),
        foil_quantity: Set(foil_quantity),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    };
    // Upsert on the unique (deck, card, section) index — created_at stays out of the
    // update set so it's preserved when the row already exists.
    DeckCard::insert(active)
        .on_conflict(
            OnConflict::columns([
                deck_card::Column::DeckId,
                deck_card::Column::CardId,
                deck_card::Column::SectionId,
            ])
            .update_columns([
                deck_card::Column::Quantity,
                deck_card::Column::FoilQuantity,
                deck_card::Column::UpdatedAt,
            ])
            .to_owned(),
        )
        .exec(&txn)
        .await?;
    txn.commit().await?;

    Ok(Json(CollectionQuantities {
        quantity,
        foil_quantity,
    }))
}

/// Change deck card printing
///
/// `PUT /api/decks/{game}/{deck_id}/cards/{id}/printing` atomically replaces the
/// printing stored for one card in one section. The target must share the old card's
/// gameplay identity; counts are preserved, or merged if the target printing is already
/// present in the section.
#[utoipa::path(
    put,
    path = "/api/decks/{game}/{deck_id}/cards/{id}/printing",
    tag = "Decks",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("deck_id" = i32, Path, description = "Deck id"),
        ("id" = String, Path, description = "Current external card id"),
    ),
    request_body = ChangeDeckCardPrintingRequest,
    responses(
        (status = 200, description = "The counts preserved on the replacement printing.", body = CollectionQuantities),
        (status = 401, description = "Missing or invalid API key."),
        (status = 403, description = "API key is read-only."),
        (status = 404, description = "Unknown game, deck, section, card, or source card row."),
        (status = 422, description = "The target is not another printing of the same card."),
    ),
)]
pub async fn change_deck_card_printing(
    State(state): State<AppState>,
    WritableUser(user): WritableUser,
    Path((game, deck_id, id)): Path<(String, i32, String)>,
    JsonBody(payload): JsonBody<ChangeDeckCardPrintingRequest>,
) -> Result<Json<CollectionQuantities>, AppError> {
    require_game(&game)?;
    let deck = load_deck(&state, user.id, &game, deck_id).await?;
    let section = load_section(&state, deck.id, payload.section_id).await?;
    let current_card = load_card(&state, &game, &id).await?;
    let replacement = load_card(&state, &game, &payload.new_card_id).await?;
    let result =
        change_deck_card_printing_in(&state, &deck, section.id, &current_card, &replacement)
            .await?;
    Ok(Json(result))
}

/// Replace the printing `deck`'s row of `current_card` in section `section_id` holds with
/// `replacement`, keeping its counts, and return the resulting counts on the replacement.
///
/// `422` unless `replacement` shares `current_card`'s gameplay identity (the same
/// `oracle_id`; when neither has one, the same name). `404` ("card not in that section") when
/// the section holds no row of `current_card`. When the section already holds a row of
/// `replacement`, the two **merge** (both counts summed, each capped at
/// [`MAX_CARD_QUANTITY`]) and the source row is deleted; otherwise the source row is
/// repointed in place. Swapping a printing for itself is a no-op that reports the current
/// counts. [`touch_deck`] is the transaction's first statement, as on every deck-card write.
///
/// The core behind [`change_deck_card_printing`]. The caller has already proved the deck is
/// theirs ([`load_deck`]), that the section is this deck's ([`load_section`]) and resolved
/// both cards in the deck's game — this checks the identity and writes.
pub(crate) async fn change_deck_card_printing_in(
    state: &AppState,
    deck: &deck::Model,
    section_id: i32,
    current_card: &card::Model,
    replacement: &card::Model,
) -> Result<CollectionQuantities, AppError> {
    change_deck_card_printing_on(&state.db, deck, section_id, current_card, replacement).await
}

/// [`change_deck_card_printing_in`] on any connection: its transaction opens on `db`, so on a
/// transaction (an MCP preview, `mcp::tools::preview`) it is a savepoint — the swap keeps its
/// own atomicity while the outer transaction decides whether anything is kept.
pub(crate) async fn change_deck_card_printing_on<C: ConnectionTrait + TransactionTrait>(
    db: &C,
    deck: &deck::Model,
    section_id: i32,
    current_card: &card::Model,
    replacement: &card::Model,
) -> Result<CollectionQuantities, AppError> {
    require_same_card(current_card, replacement)?;

    let txn = db.begin().await?;
    let now = Utc::now();
    touch_deck(&txn, deck.id, now).await?;
    let source = DeckCard::find()
        .filter(deck_card::Column::DeckId.eq(deck.id))
        .filter(deck_card::Column::CardId.eq(current_card.id))
        .filter(deck_card::Column::SectionId.eq(section_id))
        .one(&txn)
        .await?
        .ok_or_else(|| AppError::NotFound("card not in that section".to_string()))?;

    if current_card.id == replacement.id {
        txn.commit().await?;
        return Ok(CollectionQuantities {
            quantity: source.quantity,
            foil_quantity: source.foil_quantity,
        });
    }

    let existing = DeckCard::find()
        .filter(deck_card::Column::DeckId.eq(deck.id))
        .filter(deck_card::Column::CardId.eq(replacement.id))
        .filter(deck_card::Column::SectionId.eq(section_id))
        .one(&txn)
        .await?;
    let result = if let Some(target) = existing {
        let quantity = (target.quantity + source.quantity).min(MAX_CARD_QUANTITY);
        let foil_quantity = (target.foil_quantity + source.foil_quantity).min(MAX_CARD_QUANTITY);
        let mut active: deck_card::ActiveModel = target.into();
        active.quantity = Set(quantity);
        active.foil_quantity = Set(foil_quantity);
        active.updated_at = Set(now);
        active.update(&txn).await?;
        DeckCard::delete_by_id(source.id).exec(&txn).await?;
        CollectionQuantities {
            quantity,
            foil_quantity,
        }
    } else {
        let quantity = source.quantity;
        let foil_quantity = source.foil_quantity;
        let mut active: deck_card::ActiveModel = source.into();
        active.card_id = Set(replacement.id);
        active.updated_at = Set(now);
        active.update(&txn).await?;
        CollectionQuantities {
            quantity,
            foil_quantity,
        }
    };
    txn.commit().await?;

    Ok(result)
}

/// Move deck card
///
/// `PUT /api/decks/{game}/{deck_id}/cards/{id}/move` -> move a card from one of the deck's
/// sections to another. If the target already holds the card, the counts are summed and the
/// source row removed. Returns the resulting counts in the target section. `404` if the deck,
/// either section, the card, or the card-in-`from_section` isn't found.
#[utoipa::path(
    put,
    path = "/api/decks/{game}/{deck_id}/cards/{id}/move",
    tag = "Decks",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("deck_id" = i32, Path, description = "Deck id"),
        ("id" = String, Path, description = "External card id"),
    ),
    request_body = MoveDeckCardRequest,
    responses(
        (status = 200, description = "The resulting counts for the card in the target section.", body = CollectionQuantities),
        (status = 401, description = "Missing or invalid API key."),
        (status = 403, description = "API key is read-only."),
        (status = 404, description = "Unknown game, deck, either section, the card, or the card in `from_section`."),
    ),
)]
pub async fn move_deck_card(
    State(state): State<AppState>,
    WritableUser(user): WritableUser,
    Path((game, deck_id, id)): Path<(String, i32, String)>,
    JsonBody(payload): JsonBody<MoveDeckCardRequest>,
) -> Result<Json<CollectionQuantities>, AppError> {
    require_game(&game)?;
    let deck = load_deck(&state, user.id, &game, deck_id).await?;
    let from = load_section(&state, deck.id, payload.from_section_id).await?;
    let to = load_section(&state, deck.id, payload.to_section_id).await?;
    let card = load_card(&state, &game, &id).await?;
    let result = move_deck_card_between(&state, &deck, card.id, from.id, to.id).await?;
    Ok(Json(result))
}

/// Move internal card `card_id`'s row in `deck` from section `from_section_id` to
/// `to_section_id`, merging (both counts summed, capped at [`MAX_CARD_QUANTITY`]) into a row
/// the target already holds, and return the resulting counts in the target section. `404`
/// when the source section doesn't hold the card; moving onto the same section is a no-op
/// that reports the current counts.
///
/// The transactional body of [`move_deck_card`], shared with the MCP `move_deck_cards`
/// tool. The caller has already proved the deck is theirs ([`load_deck`]), that both
/// sections are this deck's, and that the card exists — this only writes. `touch_deck` is
/// the first statement, as on every deck-card write, so the deck row serialises the move
/// against every other mutation of the deck's cards.
pub(crate) async fn move_deck_card_between(
    state: &AppState,
    deck: &deck::Model,
    card_id: i32,
    from_section_id: i32,
    to_section_id: i32,
) -> Result<CollectionQuantities, AppError> {
    move_deck_card_between_on(&state.db, deck, card_id, from_section_id, to_section_id).await
}

/// [`move_deck_card_between`] on any connection (a transaction's included — its own
/// transaction is then a savepoint; see [`change_deck_card_printing_on`]).
pub(crate) async fn move_deck_card_between_on<C: ConnectionTrait + TransactionTrait>(
    db: &C,
    deck: &deck::Model,
    card_id: i32,
    from_section_id: i32,
    to_section_id: i32,
) -> Result<CollectionQuantities, AppError> {
    let txn = db.begin().await?;
    let now = Utc::now();
    touch_deck(&txn, deck.id, now).await?;
    let source = DeckCard::find()
        .filter(deck_card::Column::DeckId.eq(deck.id))
        .filter(deck_card::Column::CardId.eq(card_id))
        .filter(deck_card::Column::SectionId.eq(from_section_id))
        .one(&txn)
        .await?
        .ok_or_else(|| AppError::NotFound("card not in that section".to_string()))?;

    // No-op move: same section.
    if from_section_id == to_section_id {
        txn.commit().await?;
        return Ok(CollectionQuantities {
            quantity: source.quantity,
            foil_quantity: source.foil_quantity,
        });
    }

    let existing = DeckCard::find()
        .filter(deck_card::Column::DeckId.eq(deck.id))
        .filter(deck_card::Column::CardId.eq(card_id))
        .filter(deck_card::Column::SectionId.eq(to_section_id))
        .one(&txn)
        .await?;

    let result = if let Some(target) = existing {
        // Merge into the target row, then drop the source.
        let quantity = (target.quantity + source.quantity).min(MAX_CARD_QUANTITY);
        let foil_quantity = (target.foil_quantity + source.foil_quantity).min(MAX_CARD_QUANTITY);
        let mut active: deck_card::ActiveModel = target.into();
        active.quantity = Set(quantity);
        active.foil_quantity = Set(foil_quantity);
        active.updated_at = Set(now);
        active.update(&txn).await?;
        DeckCard::delete_by_id(source.id).exec(&txn).await?;
        CollectionQuantities {
            quantity,
            foil_quantity,
        }
    } else {
        // Just re-file the source row into the target section.
        let quantity = source.quantity;
        let foil_quantity = source.foil_quantity;
        let mut active: deck_card::ActiveModel = source.into();
        active.section_id = Set(to_section_id);
        active.updated_at = Set(now);
        active.update(&txn).await?;
        CollectionQuantities {
            quantity,
            foil_quantity,
        }
    };
    txn.commit().await?;

    Ok(result)
}

/// One signed change to a deck card row, for [`adjust_deck_cards`]: the **internal**
/// `cards.id`, the deck section it is filed under, and the deltas to its regular and foil
/// counts (`+1` adds a copy, `-1` removes one). Plain values, so an in-process caller needs
/// nothing from the HTTP layer.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DeckCardDelta {
    /// Internal `cards.id` (the caller has already resolved the external id).
    pub card_id: i32,
    /// A section of the deck (the caller has already proved it is this deck's).
    pub section_id: i32,
    /// Change to the regular (non-foil) count.
    pub quantity: i32,
    /// Change to the foil count.
    pub foil_quantity: i32,
}

/// Apply a batch of signed [`DeckCardDelta`]s to `deck`'s card rows in **one** transaction
/// and return each item's resulting `(section, card)` counts, in input order.
///
/// The delta twin of [`set_deck_card`]'s absolute `PUT`, with the semantics
/// `handlers::shared::holdings_adjust` gives the collection's `…/adjust`: each count moves
/// by its delta and **saturates at zero** (removing three of one leaves none — "remove one"
/// is a safe undo for a caller that can't read first), both counts reaching zero deletes the
/// row, and a removal on a row that doesn't exist writes nothing and reports `0/0`. A result
/// over [`MAX_CARD_QUANTITY`] is a `422` and rolls back the **whole batch** — nothing of the
/// call is written. Two items naming the same `(card, section)` compose: the second sees the
/// first's result.
///
/// Unlike `holdings_adjust` (which must fold read-modify-write into one upsert because
/// nothing else serialises a holding row), this reads each row inside the transaction and
/// writes it back, which is safe because [`touch_deck`] is the transaction's **first**
/// statement — the write that serialises every mutation of this deck's card rows (a
/// Postgres row lock on the deck, SQLite's writer lock), exactly as [`set_deck_card`] and
/// [`move_deck_card`] take it.
///
/// No REST route calls this yet: it is the core of the MCP `add_deck_cards` /
/// `remove_deck_cards` tools (quantities over MCP are always deltas). The caller has already
/// proved the deck is theirs ([`load_deck`]), every section is this deck's, and every card
/// exists.
///
/// Runs on any connection: on a transaction (an MCP preview, `mcp::tools::preview`) its own
/// transaction is a savepoint — see [`change_deck_card_printing_on`].
pub(crate) async fn adjust_deck_cards<C: ConnectionTrait + TransactionTrait>(
    db: &C,
    deck: &deck::Model,
    items: &[DeckCardDelta],
) -> Result<Vec<CollectionQuantities>, AppError> {
    let txn = db.begin().await?;
    let now = Utc::now();
    touch_deck(&txn, deck.id, now).await?;

    let mut results = Vec::with_capacity(items.len());
    for item in items {
        let existing = DeckCard::find()
            .filter(deck_card::Column::DeckId.eq(deck.id))
            .filter(deck_card::Column::CardId.eq(item.card_id))
            .filter(deck_card::Column::SectionId.eq(item.section_id))
            .one(&txn)
            .await?;
        let (old_quantity, old_foil) = existing
            .as_ref()
            .map_or((0, 0), |row| (row.quantity, row.foil_quantity));

        // i64 so an extreme delta can't overflow before the cap check sees it.
        let quantity = (i64::from(old_quantity) + i64::from(item.quantity)).max(0);
        let foil_quantity = (i64::from(old_foil) + i64::from(item.foil_quantity)).max(0);
        for (value, field) in [(quantity, "quantity"), (foil_quantity, "foil_quantity")] {
            if value > i64::from(MAX_CARD_QUANTITY) {
                txn.rollback().await?;
                return Err(AppError::Validation(format!(
                    "{field} would exceed {MAX_CARD_QUANTITY}"
                )));
            }
        }
        // Both bounded by the check above, so the narrowing is lossless.
        let (quantity, foil_quantity) = (quantity as i32, foil_quantity as i32);

        match existing {
            // Holding zero of both is "not in this section": drop the row, as the PUT does.
            Some(row) if quantity == 0 && foil_quantity == 0 => {
                DeckCard::delete_by_id(row.id).exec(&txn).await?;
            }
            Some(row) => {
                if (quantity, foil_quantity) != (row.quantity, row.foil_quantity) {
                    let mut active: deck_card::ActiveModel = row.into();
                    active.quantity = Set(quantity);
                    active.foil_quantity = Set(foil_quantity);
                    active.updated_at = Set(now);
                    active.update(&txn).await?;
                }
            }
            // Removing from nothing stays nothing: no row is created.
            None if quantity == 0 && foil_quantity == 0 => {}
            None => {
                deck_card::ActiveModel {
                    deck_id: Set(deck.id),
                    section_id: Set(item.section_id),
                    card_id: Set(item.card_id),
                    quantity: Set(quantity),
                    foil_quantity: Set(foil_quantity),
                    created_at: Set(now),
                    updated_at: Set(now),
                    ..Default::default()
                }
                .insert(&txn)
                .await?;
            }
        }
        results.push(CollectionQuantities {
            quantity,
            foil_quantity,
        });
    }
    txn.commit().await?;
    Ok(results)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use sea_orm::DatabaseConnection;

    use super::*;
    use crate::entities::prelude::{Deck, DeckSection};
    use crate::entities::{deck, deck_section};
    use crate::handlers::decks::{CreateDeckRequest, create_deck_for};
    use crate::test_support::{insert_card, insert_user, migrated_memory_db, test_config};

    /// An [`AppState`] over a fresh migrated in-memory DB (no network is touched).
    fn state_over(db: DatabaseConnection) -> AppState {
        AppState::new(
            test_config(),
            db,
            reqwest::Client::new(),
            reqwest::Client::new(),
            None,
        )
        .expect("assemble test state")
    }

    /// A state with one user, one freshly created deck (default sections seeded through the
    /// real create core), and two cards. Returns `(state, deck, section ids by name, cards)`.
    async fn fixture() -> (AppState, deck::Model, HashMap<String, i32>, [i32; 2]) {
        let db = migrated_memory_db().await;
        let user = insert_user(&db, "deck-adjust@example.com").await;
        let a = insert_card(&db, "adjust-a").await;
        let b = insert_card(&db, "adjust-b").await;
        let state = state_over(db);
        let deck = create_deck_for(
            &state,
            user,
            "mtg",
            CreateDeckRequest {
                name: "Adjust me".to_string(),
                description: None,
                format: None,
                folder_id: None,
            },
        )
        .await
        .expect("create deck");
        let sections = DeckSection::find()
            .filter(deck_section::Column::DeckId.eq(deck.id))
            .all(&state.db)
            .await
            .expect("sections")
            .into_iter()
            .map(|s| (s.name, s.id))
            .collect();
        (state, deck, sections, [a, b])
    }

    fn delta(card_id: i32, section_id: i32, quantity: i32, foil_quantity: i32) -> DeckCardDelta {
        DeckCardDelta {
            card_id,
            section_id,
            quantity,
            foil_quantity,
        }
    }

    fn pairs(results: &[CollectionQuantities]) -> Vec<(i32, i32)> {
        results
            .iter()
            .map(|r| (r.quantity, r.foil_quantity))
            .collect()
    }

    /// Every stored `(card, section, quantity, foil)` row of the deck, sorted.
    async fn rows(state: &AppState, deck_id: i32) -> Vec<(i32, i32, i32, i32)> {
        let mut rows: Vec<(i32, i32, i32, i32)> = DeckCard::find()
            .filter(deck_card::Column::DeckId.eq(deck_id))
            .all(&state.db)
            .await
            .expect("deck rows")
            .into_iter()
            .map(|r| (r.card_id, r.section_id, r.quantity, r.foil_quantity))
            .collect();
        rows.sort_unstable();
        rows
    }

    #[tokio::test]
    async fn deltas_accumulate_across_calls_and_finishes() {
        let (state, deck, sections, [a, _]) = fixture().await;
        let creatures = sections["Creatures"];

        let out = adjust_deck_cards(&state.db, &deck, &[delta(a, creatures, 2, 0)])
            .await
            .unwrap();
        assert_eq!(pairs(&out), vec![(2, 0)]);
        let out = adjust_deck_cards(&state.db, &deck, &[delta(a, creatures, 1, 1)])
            .await
            .unwrap();
        assert_eq!(pairs(&out), vec![(3, 1)]);
        assert_eq!(rows(&state, deck.id).await, vec![(a, creatures, 3, 1)]);
    }

    #[tokio::test]
    async fn a_removal_saturates_at_zero_and_both_zero_deletes_the_row() {
        let (state, deck, sections, [a, _]) = fixture().await;
        let lands = sections["Lands"];
        adjust_deck_cards(&state.db, &deck, &[delta(a, lands, 1, 2)])
            .await
            .unwrap();

        // Removing three regular copies of one leaves none, without an error; foils kept.
        let out = adjust_deck_cards(&state.db, &deck, &[delta(a, lands, -3, 0)])
            .await
            .unwrap();
        assert_eq!(pairs(&out), vec![(0, 2)]);
        assert_eq!(rows(&state, deck.id).await, vec![(a, lands, 0, 2)]);

        // Removing more foils than held empties the row: it is gone.
        let out = adjust_deck_cards(&state.db, &deck, &[delta(a, lands, 0, -5)])
            .await
            .unwrap();
        assert_eq!(pairs(&out), vec![(0, 0)]);
        assert!(rows(&state, deck.id).await.is_empty());
    }

    #[tokio::test]
    async fn a_removal_on_an_absent_row_writes_nothing() {
        let (state, deck, sections, [a, b]) = fixture().await;
        let creatures = sections["Creatures"];
        let lands = sections["Lands"];
        // The card is in the deck — but in another section, which this must not touch.
        adjust_deck_cards(&state.db, &deck, &[delta(a, lands, 1, 0)])
            .await
            .unwrap();

        let out = adjust_deck_cards(
            &state.db,
            &deck,
            &[delta(a, creatures, -1, -1), delta(b, creatures, -2, 0)],
        )
        .await
        .unwrap();
        assert_eq!(pairs(&out), vec![(0, 0), (0, 0)]);
        assert_eq!(rows(&state, deck.id).await, vec![(a, lands, 1, 0)]);
    }

    #[tokio::test]
    async fn items_naming_the_same_row_compose_within_one_call() {
        let (state, deck, sections, [a, b]) = fixture().await;
        let creatures = sections["Creatures"];

        let out = adjust_deck_cards(
            &state.db,
            &deck,
            &[
                delta(a, creatures, 2, 0),
                delta(b, creatures, 0, 1),
                // Sees the first item's 2, not the stored 0.
                delta(a, creatures, -1, 1),
                // Takes the row to zero and back up within the batch.
                delta(b, creatures, 0, -1),
                delta(b, creatures, 4, 0),
            ],
        )
        .await
        .unwrap();
        assert_eq!(pairs(&out), vec![(2, 0), (0, 1), (1, 1), (0, 0), (4, 0)]);
        assert_eq!(
            rows(&state, deck.id).await,
            vec![(a, creatures, 1, 1), (b, creatures, 4, 0)]
        );
    }

    #[tokio::test]
    async fn over_the_maximum_fails_and_rolls_back_the_whole_batch() {
        let (state, deck, sections, [a, b]) = fixture().await;
        let creatures = sections["Creatures"];
        adjust_deck_cards(
            &state.db,
            &deck,
            &[delta(a, creatures, MAX_CARD_QUANTITY, 0)],
        )
        .await
        .unwrap();
        let before = rows(&state, deck.id).await;

        // The first item alone would apply; the second overflows, so neither may be written.
        let err = adjust_deck_cards(
            &state.db,
            &deck,
            &[delta(b, creatures, 3, 0), delta(a, creatures, 1, 0)],
        )
        .await
        .unwrap_err();
        match err {
            AppError::Validation(message) => {
                assert_eq!(
                    message,
                    format!("quantity would exceed {MAX_CARD_QUANTITY}")
                )
            }
            other => panic!("expected a validation error, got {other:?}"),
        }
        assert_eq!(rows(&state, deck.id).await, before);

        // An extreme delta can't overflow the arithmetic on its way to the same refusal.
        let err = adjust_deck_cards(&state.db, &deck, &[delta(a, creatures, 0, i32::MAX)])
            .await
            .unwrap_err();
        assert!(matches!(err, AppError::Validation(_)), "{err:?}");
        let out = adjust_deck_cards(&state.db, &deck, &[delta(a, creatures, i32::MIN, 0)])
            .await
            .unwrap();
        assert_eq!(pairs(&out), vec![(0, 0)]);
    }

    #[tokio::test]
    async fn a_write_bumps_the_decks_updated_at() {
        let (state, deck, sections, [a, _]) = fixture().await;
        let stale: chrono::DateTime<Utc> = "2020-01-01T00:00:00Z".parse().unwrap();
        let mut active: deck::ActiveModel = deck.clone().into();
        active.updated_at = Set(stale);
        let deck = active.update(&state.db).await.unwrap();

        adjust_deck_cards(&state.db, &deck, &[delta(a, sections["Creatures"], 1, 0)])
            .await
            .unwrap();
        let after = Deck::find_by_id(deck.id)
            .one(&state.db)
            .await
            .unwrap()
            .unwrap();
        assert!(after.updated_at > stale, "{:?}", after.updated_at);
    }
}
