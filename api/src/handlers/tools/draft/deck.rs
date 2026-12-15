//! A finished draft as a deck: saved into the caller's decks (`POST …/sessions/{id}/deck`),
//! and — through [`draft_seat_deck_for`], the one resolver of "seat *n*'s deck" — loaded at
//! the online table (`play::LoadDeckRequest::Draft`), which is how the MCP assistant seat
//! sits down with a bot's deck.
//!
//! The save is the sealed pool's layout (`decks::from_opening`): a `Mainboard` and a `Pool`
//! flagged maybeboard, written through the one clone seam (`insert_deck_with_cards`: the
//! per-game deck cap, one transaction). With `auto_build` the auto-built 40 fill `Mainboard`
//! and the rest of the picks go to `Pool`; without it every pick is in `Pool`. The cards are
//! **not** owned and nothing touches the collection — worded (the description, the note),
//! not guarded, exactly as a saved opening is.
//!
//! **Basics are resolved, never invented.** The auto-build names basics by colour; each
//! resolves to the newest non-★ printing of `Plains`/`Island`/… through the importers'
//! resolver. A catalog without one (the offline dummy catalog has none) saves without it and
//! says so in `caveats` — a draft never fails to save over a missing land.

use std::collections::HashMap;

use axum::{Json, extract::State};
use chrono::Utc;
use sea_orm::sea_query::Expr;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
use serde::Serialize;

use crate::auth::extractor::SessionUser;
use crate::auth::username::handle_of;
use crate::collection_import::reconcile::resolve_newest_printing_by_name;
use crate::draft::build::BASIC_NAMES;
use crate::draft::{DraftCard, FactsMap};
use crate::entities::draft_session;
use crate::entities::prelude::DraftSession;
use crate::error::AppError;
use crate::extract::{JsonBody, Path};
use crate::handlers::decks::{
    BUILD_SECTION, DeckDetail, MAX_DECK_NAME, NewDeck, NewDeckCard, NewDeckSection, POOL_SECTION,
    deck_detail, insert_deck_with_cards, validate_name,
};
use crate::handlers::shared::require_game;
use crate::state::AppState;

use super::view::{decode_table, load_facts};
use super::{STATUS_COMPLETE, SaveDraftDeckRequest, bot_name, load_session};

/// What every saved draft is, said on the wire beside the deck.
pub const DRAFT_DECK_NOTE: &str = "These cards were drafted at a simulated table — not cards \
     you own. Pool is a maybeboard, so analysis and the deck's totals skip it; build the deck \
     by moving cards between Pool and Mainboard. Adding this deck to your collection would add \
     the cards in Mainboard as if you owned them.";

/// The longest product name the deck's name and description quote.
const MAX_QUOTED_PRODUCT: usize = 150;

/// Response of `POST …/draft/sessions/{id}/deck`.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct DraftDeckResponse {
    pub deck: DeckDetail,
    /// What a saved draft is ([`DRAFT_DECK_NOTE`]). Show it.
    pub note: String,
    /// What this save left out (a basic land the catalog doesn't hold). Show them.
    pub caveats: Vec<String>,
}

/// One seat's auto-built deck, resolved to catalog cards.
pub(crate) struct SeatDeck {
    pub name: String,
    /// The spells and the basics that resolved, one row per printing.
    pub main: Vec<NewDeckCard>,
    /// The rest of the seat's picks (the sideboard).
    pub sideboard: Vec<NewDeckCard>,
    pub caveats: Vec<String>,
}

/// Fold cards into one deck card per printing, in first-seen order: a foil-sheet card
/// counts toward `foil_quantity`.
fn fold(cards: &[DraftCard]) -> Vec<NewDeckCard> {
    let mut index: HashMap<i32, usize> = HashMap::new();
    let mut out: Vec<NewDeckCard> = Vec::new();
    for card in cards {
        let at = *index.entry(card.id).or_insert_with(|| {
            out.push(NewDeckCard {
                card_id: card.id,
                quantity: 0,
                foil_quantity: 0,
            });
            out.len() - 1
        });
        if card.foil {
            out[at].foil_quantity += 1;
        } else {
            out[at].quantity += 1;
        }
    }
    out
}

/// A product name cut to [`MAX_QUOTED_PRODUCT`] characters.
fn clip(name: &str) -> String {
    name.trim().chars().take(MAX_QUOTED_PRODUCT).collect()
}

/// Seat `seat`'s auto-built deck of the caller's draft `session_id`: the main deck (spells
/// plus the basics the catalog resolves) and the sideboard. `404` for a draft that isn't
/// the caller's (one not-found, like a foreign deck); `409` while it is still drafting;
/// `422` for a seat the table doesn't have. Shared by the save and the play table.
pub(crate) async fn draft_seat_deck_for(
    state: &AppState,
    user_id: i32,
    game: &str,
    session_id: i32,
    seat: u32,
) -> Result<SeatDeck, AppError> {
    let session = load_session(state, user_id, game, session_id).await?;
    if session.status != STATUS_COMPLETE {
        return Err(AppError::Conflict(
            "that draft isn't finished yet — its decks are built once every pack is picked"
                .to_string(),
        ));
    }
    let table = decode_table(&session)?;
    let Some(picks) = table.state.seats.get(seat as usize).map(|s| &s.picks) else {
        return Err(AppError::Validation(format!(
            "that draft has seats 0 to {}",
            table.players().saturating_sub(1)
        )));
    };
    // The build frozen when the draft completed; facts only for a table finished before that.
    let facts = if table.builds_frozen() {
        FactsMap::new()
    } else {
        let ids: Vec<i32> = picks.iter().map(|c| c.id).collect();
        load_facts(state, game, &ids).await?
    };
    let build = table.seat_build(seat as usize, &facts);

    let mut main = fold(&build.main);
    let mut caveats = Vec::new();
    let wanted: Vec<String> = build
        .basics
        .iter()
        .enumerate()
        .filter(|(_, n)| **n > 0)
        .map(|(colour, _)| BASIC_NAMES[colour].to_string())
        .collect();
    let resolved = resolve_newest_printing_by_name(&state.db, game, &wanted)
        .await
        .map_err(AppError::from)?;
    for (colour, count) in build.basics.iter().enumerate() {
        if *count == 0 {
            continue;
        }
        let name = BASIC_NAMES[colour];
        match resolved.get(name) {
            Some((card_id, _)) => main.push(NewDeckCard {
                card_id: *card_id,
                quantity: i32::try_from(*count).unwrap_or(i32::MAX),
                foil_quantity: 0,
            }),
            None => caveats.push(format!(
                "The catalog has no {name}, so the {count} the build called for were left out."
            )),
        }
    }

    let product = clip(&session.product_name);
    let name = if seat == 0 {
        format!("{product} draft")
    } else {
        format!("{product} draft — {}", bot_name(seat as usize))
    };
    Ok(SeatDeck {
        name: name.chars().take(MAX_DECK_NAME).collect(),
        main,
        sideboard: fold(&build.sideboard),
        caveats,
    })
}

/// Save a finished draft as a deck.
///
/// `POST …/draft/sessions/{id}/deck` `{ name?, auto_build? }` -> the new deck's detail, the
/// note and any caveats. `404` if the draft isn't yours; `409` while it is still drafting;
/// `422` for a blank/oversized name or the per-game deck cap. Import rate class (a bulk
/// deck write). Records the deck on the draft (`deck_id`); saving again makes another deck.
pub async fn save_draft_deck(
    State(state): State<AppState>,
    SessionUser(user): SessionUser,
    Path((game, id)): Path<(String, i32)>,
    JsonBody(payload): JsonBody<SaveDraftDeckRequest>,
) -> Result<Json<DraftDeckResponse>, AppError> {
    require_game(&game)?;
    let name = payload
        .name
        .map(|name| validate_name(&name, "name", MAX_DECK_NAME))
        .transpose()?;
    let session = load_session(&state, user.id, &game, id).await?;

    let (build_cards, pool_cards, caveats, default_name) = if payload.auto_build.unwrap_or(false) {
        let seat = draft_seat_deck_for(&state, user.id, &game, session.id, 0).await?;
        (seat.main, seat.sideboard, seat.caveats, seat.name)
    } else {
        if session.status != STATUS_COMPLETE {
            return Err(AppError::Conflict(
                "that draft isn't finished yet — save it once every pack is picked".to_string(),
            ));
        }
        let table = decode_table(&session)?;
        let picks = table
            .state
            .seats
            .first()
            .map(|s| s.picks.clone())
            .unwrap_or_default();
        (
            Vec::new(),
            fold(&picks),
            Vec::new(),
            format!("{} draft", clip(&session.product_name)),
        )
    };

    let deck = insert_deck_with_cards(
        &state,
        user.id,
        NewDeck {
            game: game.clone(),
            name: name.unwrap_or(default_name),
            description: Some(format!(
                "Drafted from {} at a simulated table of {} (seed {}) — cards drafted against \
                 bots, not cards you own. Pool holds the picks the deck doesn't play.",
                clip(&session.product_name),
                session.players,
                session.seed
            )),
            // No Limited entry in the format vocabulary: format-less, as a sealed pool is.
            format: None,
            folder_id: None,
        },
        vec![
            NewDeckSection {
                name: BUILD_SECTION.to_string(),
                is_maybeboard: false,
                cards: build_cards,
            },
            NewDeckSection {
                name: POOL_SECTION.to_string(),
                is_maybeboard: true,
                cards: pool_cards,
            },
        ],
    )
    .await?;

    DraftSession::update_many()
        .col_expr(draft_session::Column::DeckId, Expr::value(deck.id))
        .col_expr(draft_session::Column::UpdatedAt, Expr::value(Utc::now()))
        .filter(draft_session::Column::Id.eq(session.id))
        .filter(draft_session::Column::UserId.eq(user.id))
        .exec(&state.db)
        .await?;

    Ok(Json(DraftDeckResponse {
        deck: deck_detail(&state, &deck, handle_of(&user)).await?,
        note: DRAFT_DECK_NOTE.to_string(),
        caveats,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_fold_per_printing_and_finish() {
        let card = |id, foil| DraftCard { id, foil };
        let folded = fold(&[card(4, false), card(2, true), card(4, true), card(4, false)]);
        let shape: Vec<(i32, i32, i32)> = folded
            .iter()
            .map(|c| (c.card_id, c.quantity, c.foil_quantity))
            .collect();
        assert_eq!(shape, vec![(4, 2, 1), (2, 0, 1)]);
        assert!(DRAFT_DECK_NOTE.contains("not cards you own"));
    }
}
