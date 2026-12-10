//! Save a simulated sealed opening as a deck (issue #763, part 2) — a **sealed pool**.
//!
//! The sealed product page deals a seeded opening (`GET …/products/{id}/open?seed&copies`,
//! issue #682); this write turns *that exact opening* into one of the caller's decks, so a
//! sealed pool can be built into a 40-card deck with the ordinary deck tools. Three things
//! are load-bearing:
//!
//! * **It is the opening the user was shown.** The core re-runs the `/open` engine through
//!   [`product_opening_pool`] with the caller's `(product, seed, copies)` — the same loader,
//!   bounds (refused as `422` before anything is drawn) and SplitMix64 stream — so the pool
//!   is the `/open` response's cards, card for card. A **seed is required**: a seedless save
//!   would mint a fresh roll and store a pool nobody saw.
//! * **It is one simulated opening, not what a copy holds** (`docs/invariants.md` § Sealed
//!   products and booster odds). The response carries the run's own `caveats` and
//!   [`POOL_NOTE`]; the stored description says so too, in words that outlive the response.
//! * **The cards are not owned.** Nothing here touches the collection. The pool lands in a
//!   `Pool` section flagged `is_maybeboard`, beside one empty `Mainboard`: every analysis
//!   read and the deck's own summary skip a maybeboard, so they see only the deck being
//!   built, and so does add-to-collection — which *would* add whatever the user moves into
//!   `Mainboard`, as if they had bought it. That is worded (the description, the note, the
//!   MCP tool text), not guarded: a pool deck is an ordinary deck once saved.
//!
//! The write is the one clone seam, [`insert_deck_with_cards`]: the per-game deck cap, the
//! single transaction and the chunked insert come with it, so the save is atomic. The pool
//! folds per card and finish into the deck card's regular/foil pair (a card dealt off a foil
//! sheet is a foil copy — etched is a price, held as foil, and the opener prices an etched
//! sheet's pull as its foil), one row per printing because `deck_cards` is unique on
//! `(deck, card, section)`. The deck is format-less: the format vocabulary has no
//! Limited/Sealed entry yet, and a wrong format would have legality judge a 40-card pool
//! against constructed rules.

use std::collections::HashMap;

use axum::{Json, extract::State};
use serde::{Deserialize, Serialize};

use crate::auth::extractor::WritableUser;
use crate::auth::username::handle_of;
use crate::entities::deck;
use crate::error::AppError;
use crate::extract::{JsonBody, Path};
use crate::handlers::catalog::{OpeningPool, product_opening_pool};
use crate::handlers::shared::{load_product, require_game};
use crate::state::AppState;

use super::{
    DeckDetail, MAX_DECK_NAME, NewDeck, NewDeckCard, NewDeckSection, deck_detail,
    insert_deck_with_cards, validate_name,
};

/// The maybeboard section the pool lands in.
pub(crate) const POOL_SECTION: &str = "Pool";
/// The empty section the deck is built in — the generic board name the precon copy and the
/// deck importer file an unsorted mainboard under.
pub(crate) const BUILD_SECTION: &str = "Mainboard";

/// What every saved pool is, said on the wire beside the run's own `caveats`.
pub const POOL_NOTE: &str = "The Pool section holds one simulated opening, rolled from the \
     product's booster sheets with this seed — not the contents of a real copy, and not cards \
     you own. Build the deck by moving cards from Pool into Mainboard; Pool is a maybeboard, \
     so analysis and the deck's totals skip it. Adding this deck to your collection would add \
     the cards in Mainboard as if you owned them.";

/// The longest product name the stored description quotes — product names are upstream
/// data, and the description has its own cap.
const MAX_DESCRIBED_PRODUCT: usize = 300;

/// Body of `POST /api/decks/{game}/from-opening`.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct DeckFromOpeningRequest {
    /// The sealed product's id — the one `…/products/{id}/open` was called with.
    pub product_id: String,
    /// The seed the opening was rolled with (the `/open` response's `seed`). Required: a
    /// seedless save would store a different pool than the one shown.
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub seed: Option<u32>,
    /// How many copies were opened (default 1) — the same bounds as `/open`.
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub copies: Option<u32>,
    /// The deck's name (1–200 characters). Omitted = `"<product> pool"`.
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub name: Option<String>,
}

/// What a saved pool was, beside the new deck: the run that dealt it, and what qualifies it.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct DeckOpeningSummary {
    pub product_id: String,
    pub product_name: String,
    pub seed: u32,
    pub copies: u32,
    /// Copies the simulated opening dealt into the `Pool` section (one roll — not a count of
    /// any real copy's cards).
    pub pool_copies: u32,
    /// What every saved pool is ([`POOL_NOTE`]). Show it.
    pub note: String,
    /// The opening's own server-generated caveats, verbatim from the `/open` engine. Show them.
    pub caveats: Vec<String>,
}

/// Response of `POST /api/decks/{game}/from-opening`: the new deck's full detail (as the
/// other deck-creating routes return it) and the opening it was saved from.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct DeckFromOpeningResponse {
    pub deck: DeckDetail,
    pub opening: DeckOpeningSummary,
}

/// Save a simulated opening as a deck
///
/// `POST /api/decks/{game}/from-opening` -> re-run the seeded opening of `copies` of the
/// sealed product `product_id` (exactly what `GET …/products/{id}/open?seed&copies` dealt)
/// and save it as a new private deck of the caller's: the pool in a `Pool` maybeboard
/// section beside an empty `Mainboard`. The cards are **not** added to the collection. `404`
/// for an unknown game or product; `422` without a `seed`, for a product with no booster
/// data or past the opening bounds (36 packs / 1,200 cards) — both refused before drawing —
/// or, after the draw but before anything is written, for an opening that dealt nothing the
/// catalog holds or at the per-game deck cap.
#[utoipa::path(
    post,
    path = "/api/decks/{game}/from-opening",
    tag = "Decks",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
    ),
    request_body = DeckFromOpeningRequest,
    responses(
        (status = 200, description = "The new deck's full detail and the opening it was saved from.", body = DeckFromOpeningResponse),
        (status = 401, description = "Missing or invalid API key."),
        (status = 403, description = "API key is read-only."),
        (status = 404, description = "Unknown game or product."),
        (status = 422, description = "No seed, a blank/oversized name, no booster data, an opening past the bounds, or over the per-game deck cap."),
    ),
)]
pub async fn deck_from_opening(
    State(state): State<AppState>,
    WritableUser(user): WritableUser,
    Path(game): Path<String>,
    JsonBody(payload): JsonBody<DeckFromOpeningRequest>,
) -> Result<Json<DeckFromOpeningResponse>, AppError> {
    require_game(&game)?;
    let seed = payload.seed.ok_or_else(|| {
        AppError::Validation(
            "seed is required: pass the seed the opening was rolled with, so the saved pool is \
             the one that was shown"
                .to_string(),
        )
    })?;
    let (deck, opening) = deck_from_opening_for(
        &state,
        user.id,
        &game,
        &payload.product_id,
        seed,
        payload.copies.unwrap_or(1),
        payload.name,
    )
    .await?;
    Ok(Json(DeckFromOpeningResponse {
        deck: deck_detail(&state, &deck, handle_of(&user)).await?,
        opening,
    }))
}

/// Save the seeded opening of `copies` of `product_id` as a deck of `user_id`'s, returning
/// the new deck row and the opening's summary. `name` is held to the deck-name rule before
/// anything is read; `None` is `"<product> pool"`. `404` for an unknown product; `422` for
/// no booster data or the opening bounds (before drawing), or — after the draw, before any
/// write — an opening that dealt nothing the catalog holds, or the deck cap.
///
/// The core behind [`deck_from_opening`], shared with the MCP `create_deck` tool's
/// `from_opening`. The caller has validated `game` and charged the Import class (the REST
/// route through `UserRoute::from_path`, the tool in-tool).
pub(crate) async fn deck_from_opening_for(
    state: &AppState,
    user_id: i32,
    game: &str,
    product_id: &str,
    seed: u32,
    copies: u32,
    name: Option<String>,
) -> Result<(deck::Model, DeckOpeningSummary), AppError> {
    let name = name
        .map(|name| validate_name(&name, "name", MAX_DECK_NAME))
        .transpose()?;
    let product = load_product(state, game, product_id).await?;
    let pool = product_opening_pool(state, game, &product, seed, copies).await?;
    let pool_copies = u32::try_from(pool.cards.len()).unwrap_or(u32::MAX);
    let OpeningPool {
        seed,
        copies,
        cards,
        caveats,
    } = pool;
    let cards = fold_pool(&cards);
    if cards.is_empty() {
        return Err(AppError::Validation(
            "this opening dealt no cards the catalog holds, so there is no pool to save"
                .to_string(),
        ));
    }

    let product_name = product.name.clone();
    let deck = insert_deck_with_cards(
        state,
        user_id,
        NewDeck {
            game: game.to_string(),
            name: name.unwrap_or_else(|| default_name(&product_name)),
            description: Some(pool_description(&product_name, copies, seed)),
            // No Limited/Sealed entry in the format vocabulary: format-less, as a blank deck.
            format: None,
            folder_id: None,
        },
        vec![
            NewDeckSection {
                name: BUILD_SECTION.to_string(),
                is_maybeboard: false,
                cards: Vec::new(),
            },
            NewDeckSection {
                name: POOL_SECTION.to_string(),
                is_maybeboard: true,
                cards,
            },
        ],
    )
    .await?;

    Ok((
        deck,
        DeckOpeningSummary {
            product_id: product.external_id,
            product_name,
            seed,
            copies,
            pool_copies,
            note: POOL_NOTE.to_string(),
            caveats,
        },
    ))
}

/// Fold dealt `(card id, foil)` pairs into one deck card per printing, in first-dealt
/// order: a regular pull counts toward `quantity`, a foil-sheet pull toward `foil_quantity`.
fn fold_pool(dealt: &[(i32, bool)]) -> Vec<NewDeckCard> {
    let mut index: HashMap<i32, usize> = HashMap::new();
    let mut cards: Vec<NewDeckCard> = Vec::new();
    for &(card_id, foil) in dealt {
        let at = *index.entry(card_id).or_insert_with(|| {
            cards.push(NewDeckCard {
                card_id,
                quantity: 0,
                foil_quantity: 0,
            });
            cards.len() - 1
        });
        if foil {
            cards[at].foil_quantity += 1;
        } else {
            cards[at].quantity += 1;
        }
    }
    cards
}

/// A product name cut on a char boundary to `max` characters.
fn clip(name: &str, max: usize) -> String {
    name.trim().chars().take(max).collect()
}

/// `"<product> pool"`, fitted to [`MAX_DECK_NAME`].
fn default_name(product: &str) -> String {
    const SUFFIX: &str = " pool";
    let base = clip(product, MAX_DECK_NAME.saturating_sub(SUFFIX.len()));
    if base.is_empty() {
        "Sealed pool".to_string()
    } else {
        format!("{base}{SUFFIX}")
    }
}

/// The stored description: what the deck is (one simulated opening, replayable from its
/// seed) and what it is not (a real copy's contents, or cards the user owns).
fn pool_description(product: &str, copies: u32, seed: u32) -> String {
    format!(
        "Simulated opening of {copies} × {}, seed {seed} — one seeded roll of the product's \
         booster sheets, not the contents of a real copy. The Pool section holds every card it \
         dealt; these cards are not in your collection, so adding this deck to your collection \
         would add the cards you move into Mainboard as if you owned them.",
        clip(product, MAX_DESCRIBED_PRODUCT)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pool_folds_per_card_and_finish_in_dealt_order() {
        let folded = fold_pool(&[(7, false), (3, true), (7, false), (7, true), (3, true)]);
        let shape: Vec<(i32, i32, i32)> = folded
            .iter()
            .map(|c| (c.card_id, c.quantity, c.foil_quantity))
            .collect();
        assert_eq!(shape, vec![(7, 2, 1), (3, 0, 2)]);
        assert!(fold_pool(&[]).is_empty());
    }

    #[test]
    fn the_description_is_qualified_and_names_the_run() {
        let text = pool_description("Bloomburrow Play Booster", 6, 42);
        assert!(text.starts_with("Simulated opening of 6 × Bloomburrow Play Booster, seed 42"));
        assert!(text.contains("not the contents of a real copy"));
        assert!(text.contains("not in your collection"));
        assert!(text.chars().count() <= super::super::MAX_DECK_DESCRIPTION);
        let long = "x".repeat(10_000);
        assert!(
            pool_description(&long, 36, u32::MAX).chars().count()
                <= super::super::MAX_DECK_DESCRIPTION
        );
        assert!(POOL_NOTE.contains("one simulated opening"));
        assert!(POOL_NOTE.contains("not cards you own"));
    }

    #[test]
    fn the_default_name_fits_the_deck_name_rule() {
        assert_eq!(default_name("Test Bundle"), "Test Bundle pool");
        assert_eq!(default_name("  "), "Sealed pool");
        assert!(default_name(&"y".repeat(500)).chars().count() <= MAX_DECK_NAME);
    }
}
