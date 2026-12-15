//! `create_league` / `update_league` / `delete_league`: a league's lifecycle through
//! `create_league_for`, `update_league_for` (finishing and reopening are its `status`) and
//! `delete_league_for` — the REST `POST` / `PATCH` / `DELETE …/leagues` cores. Every bound
//! (name and format lengths, pod size, starting life, points, the 64-player roster, the
//! per-game league cap) is the core's own check.
//!
//! Write tools: `server.rs`'s dispatch refuses them for a read-only credential. `update_league`
//! (it overwrites stored settings) and `delete_league` are destructive.

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::handlers::tools::leagues::{
    CreateLeagueRequest, LEAGUE_ACTIVE, LEAGUE_FINISHED, MAX_ROSTER, UpdateLeagueRequest,
    create_league_for, delete_league_for, get_league_for, update_league_for,
};

use super::super::{ToolContext, ToolFailure, input_schema, resolve_game, write};
use super::view::{self, LeagueView};
use super::{LEAGUE_CONFIRMATION, LEAGUE_DELETE_CONFIRMATION};

pub const CREATE_NAME: &str = "create_league";
pub const UPDATE_NAME: &str = "update_league";
pub const DELETE_NAME: &str = "delete_league";

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct CreateLeagueInput {
    #[schemars(length(min = 1, max = 200))]
    pub name: String,
    /// Free text, e.g. "commander"; its games are started in it.
    #[serde(default)]
    #[schemars(length(max = 50))]
    #[schemars(with = "String")]
    pub format: Option<String>,
    /// The table size pairing aims for. Default 4.
    #[serde(default)]
    #[schemars(range(min = 2, max = 12))]
    #[schemars(with = "i32")]
    pub pod_size: Option<i32>,
    /// What its games start on. Default 40.
    #[serde(default)]
    #[schemars(range(min = 1, max = 9999))]
    #[schemars(with = "i32")]
    pub starting_life: Option<i32>,
    /// Default 3; a bye scores a win.
    #[serde(default)]
    #[schemars(range(min = 0, max = 100))]
    #[schemars(with = "i32")]
    pub win_points: Option<i32>,
    /// Default 1.
    #[serde(default)]
    #[schemars(range(min = 0, max = 100))]
    #[schemars(with = "i32")]
    pub draw_points: Option<i32>,
    /// Default 0.
    #[serde(default)]
    #[schemars(range(min = 0, max = 100))]
    #[schemars(with = "i32")]
    pub loss_points: Option<i32>,
    /// The starting roster, by name (unique ignoring case).
    #[serde(default)]
    #[schemars(length(max = 64))]
    pub players: Vec<String>,
    /// Default "mtg", the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

// A league's status.
#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(rename_all = "lowercase")]
pub enum LeagueStatus {
    Active,
    Finished,
}

impl LeagueStatus {
    fn slug(self) -> &'static str {
        match self {
            Self::Active => LEAGUE_ACTIVE,
            Self::Finished => LEAGUE_FINISHED,
        }
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct UpdateLeagueInput {
    pub league_id: i32,
    #[serde(default)]
    #[schemars(length(min = 1, max = 200))]
    #[schemars(with = "String")]
    pub name: Option<String>,
    /// "" clears it.
    #[serde(default)]
    #[schemars(length(max = 50))]
    #[schemars(with = "String")]
    pub format: Option<String>,
    #[serde(default)]
    #[schemars(range(min = 2, max = 12))]
    #[schemars(with = "i32")]
    pub pod_size: Option<i32>,
    #[serde(default)]
    #[schemars(range(min = 1, max = 9999))]
    #[schemars(with = "i32")]
    pub starting_life: Option<i32>,
    #[serde(default)]
    #[schemars(range(min = 0, max = 100))]
    #[schemars(with = "i32")]
    pub win_points: Option<i32>,
    #[serde(default)]
    #[schemars(range(min = 0, max = 100))]
    #[schemars(with = "i32")]
    pub draw_points: Option<i32>,
    #[serde(default)]
    #[schemars(range(min = 0, max = 100))]
    #[schemars(with = "i32")]
    pub loss_points: Option<i32>,
    /// "finished" freezes its players and tables; "active" reopens it.
    #[serde(default)]
    #[schemars(with = "LeagueStatus")]
    pub status: Option<LeagueStatus>,
    /// Default "mtg", the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct DeleteLeagueInput {
    pub league_id: i32,
    /// Default "mtg", the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

/// What `delete_league` answers: the league that no longer exists, as it stood.
#[derive(Debug, Serialize)]
pub struct DeletedLeague {
    pub deleted: bool,
    pub league_id: i32,
    pub name: String,
    pub player_count: i64,
    pub round_count: i64,
    pub match_count: i64,
}

pub fn create_tool() -> Tool {
    Tool::new(
        CREATE_NAME,
        format!(
            "Start a league or pod: a roster that plays rounds of life-counter games, scored \
             into standings. {LEAGUE_CONFIRMATION}"
        ),
        input_schema::<CreateLeagueInput>(),
    )
    .with_title("Create a league")
    .with_annotations(write("Create a league", false))
}

pub fn update_tool() -> Tool {
    Tool::new(
        UPDATE_NAME,
        format!(
            "Change a league's settings, or finish or reopen it — works on a finished league. \
             Give at least one; absent fields are unchanged. A points change re-scores every \
             recorded result. {LEAGUE_CONFIRMATION}"
        ),
        input_schema::<UpdateLeagueInput>(),
    )
    .with_title("Edit a league")
    .with_annotations(write("Edit a league", true))
}

pub fn delete_tool() -> Tool {
    Tool::new(
        DELETE_NAME,
        format!(
            "Delete a league with its players, rounds and standings. This cannot be undone; \
             its life-counter games are kept (they just stop being league tables). \
             {LEAGUE_DELETE_CONFIRMATION}"
        ),
        input_schema::<DeleteLeagueInput>(),
    )
    .with_title("Delete a league")
    .with_annotations(write("Delete a league", true))
}

/// The core's request, refusing a roster over the cap before anything is read.
fn create_request(input: CreateLeagueInput) -> Result<CreateLeagueRequest, ToolFailure> {
    if input.players.len() > MAX_ROSTER {
        return Err(ToolFailure::new(format!(
            "players must contain at most {MAX_ROSTER} entries"
        )));
    }
    Ok(CreateLeagueRequest {
        name: input.name,
        format: input.format,
        pod_size: input.pod_size,
        starting_life: input.starting_life,
        win_points: input.win_points,
        draw_points: input.draw_points,
        loss_points: input.loss_points,
        players: input.players,
    })
}

/// The core's request, refusing an edit that names nothing to change.
fn update_request(input: UpdateLeagueInput) -> Result<UpdateLeagueRequest, ToolFailure> {
    let request = UpdateLeagueRequest {
        name: input.name,
        format: input.format,
        pod_size: input.pod_size,
        starting_life: input.starting_life,
        win_points: input.win_points,
        draw_points: input.draw_points,
        loss_points: input.loss_points,
        status: input.status.map(|s| s.slug().to_string()),
    };
    let UpdateLeagueRequest {
        name,
        format,
        pod_size,
        starting_life,
        win_points,
        draw_points,
        loss_points,
        status,
    } = &request;
    let named = name.is_some()
        || format.is_some()
        || pod_size.is_some()
        || starting_life.is_some()
        || win_points.is_some()
        || draw_points.is_some()
        || loss_points.is_some()
        || status.is_some();
    if !named {
        return Err(ToolFailure::new(
            "give at least one setting to change (name, format, pod_size, starting_life, \
             win_points, draw_points, loss_points or status)",
        ));
    }
    Ok(request)
}

pub async fn create(
    ctx: &ToolContext<'_>,
    input: CreateLeagueInput,
) -> Result<LeagueView, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let request = create_request(input)?;
    let detail = create_league_for(ctx.state, ctx.principal.user.id, &game, request).await?;
    Ok(view::league(ctx.links, detail, None, 1))
}

pub async fn update(
    ctx: &ToolContext<'_>,
    input: UpdateLeagueInput,
) -> Result<LeagueView, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let league_id = input.league_id;
    let request = update_request(input)?;
    let detail =
        update_league_for(ctx.state, ctx.principal.user.id, &game, league_id, request).await?;
    Ok(view::league(ctx.links, detail, None, 1))
}

pub async fn delete(
    ctx: &ToolContext<'_>,
    input: DeleteLeagueInput,
) -> Result<DeletedLeague, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let user_id = ctx.principal.user.id;
    // Read first (the same owner-scoped `load_league`, so a foreign or unknown league is the one
    // not-found) to report what is about to go.
    let league = get_league_for(ctx.state, user_id, &game, input.league_id)
        .await?
        .league;
    delete_league_for(ctx.state, user_id, &game, input.league_id).await?;
    Ok(DeletedLeague {
        deleted: true,
        league_id: league.id,
        name: league.name,
        player_count: league.player_count,
        round_count: league.round_count,
        match_count: league.match_count,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn update(status: Option<LeagueStatus>, name: Option<&str>) -> UpdateLeagueInput {
        UpdateLeagueInput {
            league_id: 1,
            name: name.map(str::to_string),
            format: None,
            pod_size: None,
            starting_life: None,
            win_points: None,
            draw_points: None,
            loss_points: None,
            status,
            game: None,
        }
    }

    #[test]
    fn an_edit_names_something_and_status_uses_the_cores_vocabulary() {
        assert!(update_request(update(None, None)).is_err());
        let finish = update_request(update(Some(LeagueStatus::Finished), None)).unwrap();
        assert_eq!(finish.status.as_deref(), Some(LEAGUE_FINISHED));
        let reopen = update_request(update(Some(LeagueStatus::Active), None)).unwrap();
        assert_eq!(reopen.status.as_deref(), Some(LEAGUE_ACTIVE));
        let renamed = update_request(update(None, Some("Tuesday pod"))).unwrap();
        assert_eq!(renamed.name.as_deref(), Some("Tuesday pod"));
        assert_eq!(renamed.status, None);
    }

    #[test]
    fn a_roster_over_the_cap_is_refused_up_front() {
        let input = |n: usize| CreateLeagueInput {
            name: "Pod".to_string(),
            format: None,
            pod_size: None,
            starting_life: None,
            win_points: None,
            draw_points: None,
            loss_points: None,
            players: (0..n).map(|i| format!("P{i}")).collect(),
            game: None,
        };
        assert!(create_request(input(MAX_ROSTER)).is_ok());
        assert!(create_request(input(MAX_ROSTER + 1)).is_err());
    }
}
