//! `load_play_deck`: put a deck into the assistant's seat — one of the user's decks (its
//! `deck_id` from list_decks) or a published precon (its slug from search_precons) — and say
//! ready. The REST seat routes' own cores (`seats::load_seat_deck_for`, then
//! `set_seat_ready_for`), so a deck resolves exactly as it would for the user: the command zone
//! read off the deck, a companion in the command zone, the sideboard in the seat's own hidden
//! sideboard zone, the maybeboard skipped, the 400-card cap over all of it, a 422 naming any
//! card that doesn't resolve. Lobby only.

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
    /// The table's invite code (you must have joined it with join_play_room).
    pub room_code: String,
    /// One of the user's decks: its deck_id from list_decks. Give exactly one of deck_id /
    /// precon.
    #[serde(default)]
    #[schemars(with = "i64")]
    pub deck_id: Option<i64>,
    /// A published preconstructed deck: its slug from search_precons. Give exactly one of
    /// deck_id / precon.
    #[serde(default)]
    #[schemars(with = "String")]
    pub precon: Option<String>,
    /// Say you're ready once it is loaded (default true; loading always clears ready first).
    #[serde(default)]
    #[schemars(with = "bool")]
    pub ready: Option<bool>,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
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
            "Load the deck you will play into your assistant seat at a play table, before the \
             game starts: one of the user's decks (deck_id from list_decks) or a published \
             precon (precon, a slug from search_precons). Commander tables put the deck's \
             commander in the command zone; a companion starts in the command zone in every \
             format, and the sideboard in your own sideboard — cards outside the game only you \
             see (the others see its count), which move_card brings in once the game starts; \
             the maybeboard stays out. Loading \
             again replaces the deck. With ready (default true) your seat says it is ready; \
             the host starts the game in the TCGLense app. {PLAY_CARVE_OUT}"
        ),
        input_schema::<LoadPlayDeckInput>(),
    )
    .with_title("Load a deck at a play table")
    .with_annotations(write("Load a deck at a play table", true))
}

pub async fn run(
    ctx: &ToolContext<'_>,
    input: LoadPlayDeckInput,
) -> Result<LoadPlayDeckOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let request = match (input.deck_id, trimmed(input.precon.as_deref())) {
        (Some(deck_id), None) => LoadDeckRequest::Deck {
            deck_id: resolve_deck_id(deck_id)?,
        },
        (None, Some(slug)) => {
            super::super::check_len("precon", slug, MAX_SLUG)?;
            LoadDeckRequest::Precon {
                slug: slug.to_string(),
            }
        }
        _ => return Err(ToolFailure::new("give exactly one of deck_id or precon")),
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
