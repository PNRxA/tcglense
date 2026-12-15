//! `load_play_deck`: put a deck into the assistant's seat — one of the user's decks (its
//! `deck_id` from list_decks), a published precon (its slug from search_precons) or a **bot's**
//! auto-built deck from one of the user's finished drafts (`draft_id` + `draft_seat`) — and say
//! ready. The REST seat routes' own cores (`seats::load_seat_deck_for`, then
//! `set_seat_ready_for`), so a deck resolves exactly as it would for the user: the command zone
//! read off the deck, a companion in the command zone, the sideboard in the seat's own hidden
//! sideboard zone, the maybeboard skipped, the 400-card cap over all of it, a 422 naming any
//! card that doesn't resolve. Lobby only.
//!
//! A draft seat is bot seats only (`draft_seat` ≥ 1, refused here before any read): seat 0 is
//! the user's own picks, which the assistant must never sit down with — the same reason the
//! deck seal hides the user's loaded deck. `draft_id`/`draft_seat` are deliberately **not**
//! in `mcp::seal::DECK_ARGUMENTS`: they address a draft session, not a deck of the account,
//! and the only deck they can resolve to is a bot's pile, which holds none of the user's
//! picks (the seal's schema walk keys on "deck" in a property name, which these lack by
//! design, not by accident — a seat-0 load, the one that would reveal the user's cards, is
//! refused outright instead).

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::handlers::tools::play::seats::{load_seat_deck_for, set_seat_ready_for};
use crate::handlers::tools::play::{LoadDeckRequest, require_lobby};

use super::super::{
    ToolContext, ToolFailure, input_schema, resolve_deck_id, resolve_game, trimmed, write,
};
use super::view::LobbySeat;
use super::{PLAY_CARVE_OUT, assistant_seat};

pub const NAME: &str = "load_play_deck";
/// Longest precon slug accepted.
const MAX_SLUG: usize = 200;

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct LoadPlayDeckInput {
    /// Invite code of a table you joined.
    pub room_code: String,
    /// From list_decks. Give exactly one of deck_id / precon / draft_id.
    #[serde(default)]
    #[schemars(with = "i64")]
    pub deck_id: Option<i64>,
    /// A precon's `slug` (search_precons).
    #[serde(default)]
    #[schemars(with = "String")]
    pub precon: Option<String>,
    /// One of the user's finished drafts, as the user names it; with draft_seat.
    #[serde(default)]
    #[schemars(with = "i64")]
    pub draft_id: Option<i64>,
    /// The bot seat whose auto-built deck to play.
    #[serde(default)]
    #[schemars(with = "u32", range(min = 1, max = 7))]
    pub draft_seat: Option<i64>,
    /// Say you're ready once loaded. Default true (a load always clears ready first).
    #[serde(default)]
    #[schemars(with = "bool")]
    pub ready: Option<bool>,
    /// Default "mtg", the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct LoadPlayDeckOutput {
    pub room_code: String,
    pub seat: LobbySeat,
}

pub fn tool() -> Tool {
    Tool::new(
        NAME,
        format!(
            "Load the deck you will play into your assistant seat before the game starts: one \
             of the user's decks, a published precon, or a bot's deck from one of the user's \
             finished drafts (never their own seat). Commander tables put its commander in \
             the command zone; a companion starts there in every format; the sideboard goes to \
             your own sideboard (cards outside the game only you see; others see its count), \
             which move_card brings in during the game; the maybeboard stays out. Loading again \
             replaces the deck. The host starts the game in the TCGLense app. {PLAY_CARVE_OUT}"
        ),
        input_schema::<LoadPlayDeckInput>(),
    )
    .with_title("Load a deck at a play table")
    .with_annotations(write("Load a deck at a play table", true))
}

/// The bot seats of a table: seat 0 is the user's, and a table seats at most eight.
const MAX_DRAFT_SEAT: i64 = 7;

/// A `draft_id` + `draft_seat` pair as the play core's request — bot seats only.
fn draft_request(draft_id: i64, seat: Option<i64>) -> Result<LoadDeckRequest, ToolFailure> {
    let session_id = i32::try_from(draft_id)
        .ok()
        .filter(|id| *id >= 1)
        .ok_or_else(|| ToolFailure::new("draft_id must be a positive integer"))?;
    let seat = match seat {
        Some(0) => {
            return Err(ToolFailure::new(
                "seat 0 is the user's own draft, which you may not load; give a bot's seat",
            ));
        }
        Some(seat @ 1..=MAX_DRAFT_SEAT) => seat as u32,
        Some(_) => {
            return Err(ToolFailure::new(format!(
                "draft_seat must be between 1 and {MAX_DRAFT_SEAT}"
            )));
        }
        None => return Err(ToolFailure::new("draft_id needs a draft_seat")),
    };
    Ok(LoadDeckRequest::Draft { session_id, seat })
}

pub async fn run(
    ctx: &ToolContext<'_>,
    input: LoadPlayDeckInput,
) -> Result<LoadPlayDeckOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    // A stray `draft_seat` beside a deck or precon would otherwise be dropped silently and
    // the other source loaded — a different deck than the one meant.
    if input.draft_seat.is_some() && input.draft_id.is_none() {
        return Err(ToolFailure::new(
            "draft_seat goes with draft_id: give draft_id and draft_seat together, or only \
             deck_id or precon",
        ));
    }
    let request = match (
        input.deck_id,
        trimmed(input.precon.as_deref()),
        input.draft_id,
    ) {
        (Some(deck_id), None, None) => LoadDeckRequest::Deck {
            deck_id: resolve_deck_id(deck_id)?,
        },
        (None, None, Some(draft_id)) => draft_request(draft_id, input.draft_seat)?,
        (None, Some(slug), None) => {
            super::super::check_len("precon", slug, MAX_SLUG)?;
            LoadDeckRequest::Precon {
                slug: slug.to_string(),
            }
        }
        _ => {
            return Err(ToolFailure::new(
                "give exactly one of deck_id, precon or draft_id",
            ));
        }
    };
    let (room, seat) = assistant_seat(ctx, &game, &input.room_code).await?;
    require_lobby(&room)?;
    let mut view = load_seat_deck_for(
        ctx.state,
        &game,
        &room,
        &seat,
        Some(&ctx.principal.user),
        request,
    )
    .await?;
    if input.ready.unwrap_or(true) {
        // Re-read: the load just wrote the seat's deck, and readying checks it has one.
        let (room, seat) = assistant_seat(ctx, &game, &room.code).await?;
        view = set_seat_ready_for(ctx.state, &room, &seat, true).await?;
    }
    Ok(LoadPlayDeckOutput {
        room_code: room.code,
        seat: LobbySeat::from_view(&view, seat.id),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_draft_load_is_a_bot_seat_only() {
        assert!(matches!(
            draft_request(3, Some(2)),
            Ok(LoadDeckRequest::Draft {
                session_id: 3,
                seat: 2
            })
        ));
        for (id, seat) in [
            (3, Some(0)),
            (3, None),
            (3, Some(8)),
            (3, Some(-1)),
            (0, Some(1)),
        ] {
            assert!(draft_request(id, seat).is_err(), "{id} {seat:?}");
        }
        let refused = draft_request(3, Some(0)).err().map(|e| e.0);
        assert!(
            refused
                .as_deref()
                .is_some_and(|m| m.contains("user's own draft")),
            "{refused:?}"
        );
    }
}
