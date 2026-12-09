//! `finish_life_game`: record a tracked game's result through `finish_session_for` (the REST
//! `POST …/sessions/{id}/finish` core). A finished game's result, life totals, players and
//! history are frozen (only its name, format and tracked counters stay editable, and it can
//! still be deleted) and it counts towards the per-deck record, so this requires the user's explicit confirmation
//! ([`super::FINISH_CONFIRMATION`]).
//!
//! A write tool: `server.rs`'s dispatch refuses it for a read-only credential.

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::Deserialize;

use crate::handlers::tools::life::finish_session_for;

use super::super::{ToolContext, ToolFailure, input_schema, resolve_game, write};
use super::FINISH_CONFIRMATION;
use super::view::{self, LifeGameDetail};

pub const NAME: &str = "finish_life_game";

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct FinishLifeGameInput {
    /// The tracked game's `id`. It must be active.
    pub game_id: i32,
    /// The winning player's id; every other player loses. Give this or `draw: true`.
    #[serde(default)]
    #[schemars(with = "i32")]
    pub winner_player_id: Option<i32>,
    /// true to record a draw for the whole table. Give this or `winner_player_id`.
    #[serde(default)]
    #[schemars(with = "bool")]
    pub draw: Option<bool>,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

pub fn tool() -> Tool {
    Tool::new(
        NAME,
        format!(
            "Record a tracked game's result: winner_player_id wins and every other player \
             loses, or draw: true for the whole table. The game becomes finished — its \
             result, life totals, players and history can no longer be changed (its name, \
             format and tracked counters still can, and it can still be deleted) — and counts \
             towards each deck's record. Returns the finished game. {FINISH_CONFIRMATION}"
        ),
        input_schema::<FinishLifeGameInput>(),
    )
    .with_title("Finish a life-counter game")
    .with_annotations(write("Finish a life-counter game", false))
}

/// The winner to record (`None` = a draw), from exactly one of the two arguments.
fn outcome(input: &FinishLifeGameInput) -> Result<Option<i32>, ToolFailure> {
    match (input.winner_player_id, input.draw.unwrap_or(false)) {
        (Some(winner), false) => Ok(Some(winner)),
        (None, true) => Ok(None),
        _ => Err(ToolFailure::new(
            "give exactly one of winner_player_id or draw: true",
        )),
    }
}

pub async fn run(
    ctx: &ToolContext<'_>,
    input: FinishLifeGameInput,
) -> Result<LifeGameDetail, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let winner = outcome(&input)?;
    let detail = finish_session_for(
        ctx.state,
        ctx.principal.user.id,
        &game,
        input.game_id,
        winner,
    )
    .await?;
    Ok(view::detail(ctx.links, detail))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(winner_player_id: Option<i32>, draw: Option<bool>) -> FinishLifeGameInput {
        FinishLifeGameInput {
            game_id: 1,
            winner_player_id,
            draw,
            game: None,
        }
    }

    #[test]
    fn exactly_one_of_a_winner_or_a_draw() {
        assert_eq!(outcome(&input(Some(4), None)).unwrap(), Some(4));
        assert_eq!(outcome(&input(Some(4), Some(false))).unwrap(), Some(4));
        assert_eq!(outcome(&input(None, Some(true))).unwrap(), None);
        assert!(outcome(&input(None, None)).is_err(), "no silent draw");
        assert!(outcome(&input(None, Some(false))).is_err());
        assert!(outcome(&input(Some(4), Some(true))).is_err());
    }
}
