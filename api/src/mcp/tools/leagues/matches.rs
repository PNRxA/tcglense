//! A league's tables: `pair_league_round` (`create_round_for` — the server draws the pairing),
//! `add_league_match` (by hand, `create_match_for`, or by attaching a tracked game,
//! `attach_match_for` — exactly one per call), `delete_league_match` (`delete_match_for`) and
//! `start_league_match` (`start_match_for`, answering the new life-counter game in the life
//! tools' own shape so they take it from there). A table is addressed by its match `id`
//! (`get_league`), a player by its roster `id`, an attached game by its life-counter `game_id`.
//!
//! Every core locks the league row first and reads its gates through that transaction (a round
//! still being played, the next table number, the caps); a finished league is its 409, and no
//! call here deletes a life-counter game — deleting a table only unlinks it.
//!
//! Write tools: `server.rs`'s dispatch refuses them for a read-only credential.
//! `delete_league_match` is destructive.

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::Deserialize;

use crate::handlers::tools::leagues::{
    AttachLeagueMatchRequest, CreateLeagueMatchRequest, CreateLeagueRoundRequest, MAX_POD_SIZE,
    attach_match_for, create_match_for, create_round_for, delete_match_for, start_match_for,
};

use super::super::life::view::{self as life_view, LifeGameDetail};
use super::super::{ToolContext, ToolFailure, input_schema, resolve_game, write};
use super::LEAGUE_MATCH_CONFIRMATION;
use super::read::round_arg;
use super::view::{self, LeagueView};

pub const PAIR_NAME: &str = "pair_league_round";
pub const ADD_NAME: &str = "add_league_match";
pub const DELETE_NAME: &str = "delete_league_match";
pub const START_NAME: &str = "start_league_match";

// How the server draws a round.
#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(rename_all = "lowercase")]
pub enum PairingMethod {
    /// Like scores meet, ties at random (round 1 is random).
    Swiss,
    Random,
}

impl PairingMethod {
    fn slug(self) -> &'static str {
        match self {
            Self::Swiss => "swiss",
            Self::Random => "random",
        }
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct PairLeagueRoundInput {
    pub league_id: i32,
    /// Default swiss.
    #[serde(default)]
    #[schemars(with = "PairingMethod")]
    pub method: Option<PairingMethod>,
    /// This round only; default the league's.
    #[serde(default)]
    #[schemars(range(min = 2, max = 12))]
    #[schemars(with = "i32")]
    pub pod_size: Option<i32>,
    /// Default "mtg", the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct AddLeagueMatchInput {
    pub league_id: i32,
    /// The table's players in seat order (one = a bye); not with game_id.
    #[serde(default)]
    #[schemars(length(min = 1, max = 12))]
    #[schemars(with = "Vec<i32>")]
    pub player_ids: Option<Vec<i32>>,
    /// A tracked game (list_life_games), active or finished, to file as this table: its
    /// players are matched to the roster by name, an unknown name joins it.
    #[serde(default)]
    #[schemars(with = "i32")]
    pub game_id: Option<i32>,
    /// Default the latest round (1 if none).
    #[serde(default)]
    #[schemars(range(min = 1, max = 100))]
    #[schemars(with = "i32")]
    pub round: Option<i32>,
    /// Default "mtg", the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct LeagueMatchInput {
    pub league_id: i32,
    pub match_id: i32,
    /// Default "mtg", the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

pub fn pair_tool() -> Tool {
    Tool::new(
        PAIR_NAME,
        format!(
            "Draw a league's next round: the server pairs every player not dropped into tables \
             (at pod size 2 an odd player out gets a bye and rematches are avoided). The \
             latest round must have no pending or active table. {LEAGUE_MATCH_CONFIRMATION}"
        ),
        input_schema::<PairLeagueRoundInput>(),
    )
    .with_title("Pair a league round")
    .with_annotations(write("Pair a league round", false))
}

pub fn add_tool() -> Tool {
    Tool::new(
        ADD_NAME,
        format!(
            "Add a table to a league round as its next table: pair players by hand \
             (player_ids), or file an existing life-counter game (game_id) — a finished one \
             counts in the standings at once. {LEAGUE_MATCH_CONFIRMATION}"
        ),
        input_schema::<AddLeagueMatchInput>(),
    )
    .with_title("Add a league table")
    .with_annotations(write("Add a league table", false))
}

pub fn delete_tool() -> Tool {
    Tool::new(
        DELETE_NAME,
        format!(
            "Delete a league table (or bye). Its life-counter game is kept but no longer \
             counts in the standings. {LEAGUE_MATCH_CONFIRMATION}"
        ),
        input_schema::<LeagueMatchInput>(),
    )
    .with_title("Delete a league table")
    .with_annotations(write("Delete a league table", true))
}

pub fn start_tool() -> Tool {
    Tool::new(
        START_NAME,
        format!(
            "Start a pending league table's life-counter game — its players with their \
             default decks or commanders, the league's format and starting life — and answer \
             it as start_life_game does: record it with change_life and finish_life_game, and \
             the standings count it once finished. {LEAGUE_MATCH_CONFIRMATION}"
        ),
        input_schema::<LeagueMatchInput>(),
    )
    .with_title("Start a league table")
    .with_annotations(write("Start a league table", false))
}

/// Which `add_league_match` form a call is — exactly one of the two.
enum AddForm {
    ByHand(Vec<i32>),
    Attach(i32),
}

fn add_form(player_ids: Option<Vec<i32>>, game_id: Option<i32>) -> Result<AddForm, ToolFailure> {
    match (player_ids, game_id) {
        (Some(ids), None) => {
            if ids.is_empty() || ids.len() > MAX_POD_SIZE {
                return Err(ToolFailure::new(format!(
                    "player_ids must contain 1 to {MAX_POD_SIZE} entries"
                )));
            }
            Ok(AddForm::ByHand(ids))
        }
        (None, Some(id)) => Ok(AddForm::Attach(id)),
        _ => Err(ToolFailure::new(
            "give exactly one of player_ids (pair by hand) or game_id (attach a tracked game)",
        )),
    }
}

pub async fn pair(
    ctx: &ToolContext<'_>,
    input: PairLeagueRoundInput,
) -> Result<LeagueView, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let request = CreateLeagueRoundRequest {
        method: input.method.map(|m| m.slug().to_string()),
        pod_size: input.pod_size,
    };
    let detail = create_round_for(
        ctx.state,
        ctx.principal.user.id,
        &game,
        input.league_id,
        request,
    )
    .await?;
    Ok(view::league(ctx.links, detail, None, 1))
}

pub async fn add(
    ctx: &ToolContext<'_>,
    input: AddLeagueMatchInput,
) -> Result<LeagueView, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let round = round_arg(input.round)?;
    let user_id = ctx.principal.user.id;
    let detail = match add_form(input.player_ids, input.game_id)? {
        AddForm::ByHand(player_ids) => {
            let request = CreateLeagueMatchRequest { player_ids, round };
            create_match_for(ctx.state, user_id, &game, input.league_id, request).await?
        }
        AddForm::Attach(session_id) => {
            let request = AttachLeagueMatchRequest { session_id, round };
            attach_match_for(ctx.state, user_id, &game, input.league_id, request).await?
        }
    };
    Ok(view::league(ctx.links, detail, None, 1))
}

pub async fn delete(
    ctx: &ToolContext<'_>,
    input: LeagueMatchInput,
) -> Result<LeagueView, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let detail = delete_match_for(
        ctx.state,
        ctx.principal.user.id,
        &game,
        input.league_id,
        input.match_id,
    )
    .await?;
    Ok(view::league(ctx.links, detail, None, 1))
}

pub async fn start(
    ctx: &ToolContext<'_>,
    input: LeagueMatchInput,
) -> Result<LifeGameDetail, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let started = start_match_for(
        ctx.state,
        ctx.principal.user.id,
        &game,
        input.league_id,
        input.match_id,
    )
    .await?;
    Ok(life_view::detail(ctx.links, started.session))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_table_is_paired_by_hand_or_attached_never_both() {
        assert!(matches!(
            add_form(Some(vec![1, 2]), None),
            Ok(AddForm::ByHand(_))
        ));
        assert!(matches!(add_form(None, Some(7)), Ok(AddForm::Attach(7))));
        assert!(add_form(None, None).is_err());
        assert!(add_form(Some(vec![1]), Some(7)).is_err());
        assert!(add_form(Some(Vec::new()), None).is_err());
        assert!(add_form(Some((1..=13).collect()), None).is_err());
        assert!(add_form(Some(vec![1]), None).is_ok(), "a bye");
    }

    #[test]
    fn methods_use_the_cores_slugs() {
        use crate::handlers::tools::leagues::pairing::Method;
        for method in [PairingMethod::Swiss, PairingMethod::Random] {
            assert!(Method::parse(Some(method.slug())).is_some());
        }
    }
}
