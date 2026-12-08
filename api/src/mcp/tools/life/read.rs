//! The three life-counter reads: `list_life_games` (over `list_sessions_for`), `get_life_game`
//! (over `get_session_for`) and `get_deck_records` (over `deck_records_for`).

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::handlers::tools::life::{
    LifeDeckRecord, STATUS_ACTIVE, STATUS_FINISHED, deck_records_for, get_session_for,
    list_sessions_for,
};

use super::super::{ToolContext, ToolFailure, input_schema, read_only, resolve_game};
use super::view::{self, LifeGame, LifeGameDetail};

pub const LIST_NAME: &str = "list_life_games";
pub const GET_NAME: &str = "get_life_game";
pub const RECORDS_NAME: &str = "get_deck_records";
/// Default / most games `list_life_games` returns.
pub const DEFAULT_LIST_LIMIT: u64 = 10;
pub const MAX_LIST_LIMIT: u64 = 20;
/// Most deck records `get_deck_records` returns.
pub const MAX_RECORDS: usize = 50;

/// Which games to list.
#[derive(Debug, Clone, Copy, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(rename_all = "lowercase")]
pub enum LifeGameStatus {
    /// Still being played.
    Active,
    /// Result recorded.
    Finished,
}

impl LifeGameStatus {
    fn slug(self) -> &'static str {
        match self {
            Self::Active => STATUS_ACTIVE,
            Self::Finished => STATUS_FINISHED,
        }
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct ListLifeGamesInput {
    /// "active" for games still being played (how to find the game in progress), "finished"
    /// for played ones. Default: both.
    #[serde(default)]
    #[schemars(with = "LifeGameStatus")]
    pub status: Option<LifeGameStatus>,
    /// How many games to return, newest first: 1–20, default 10.
    #[serde(default)]
    #[schemars(range(min = 1, max = 20))]
    #[schemars(with = "u64")]
    pub limit: Option<u64>,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ListLifeGamesOutput {
    pub games: Vec<LifeGame>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct GetLifeGameInput {
    /// The tracked game's `id` (from list_life_games).
    pub game_id: i32,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct GetDeckRecordsInput {
    /// Narrow to one of the user's decks (its deck_id from list_decks). Default: every deck
    /// that has been played.
    #[serde(default)]
    #[schemars(with = "i32")]
    pub deck_id: Option<i32>,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct GetDeckRecordsOutput {
    pub records: Vec<LifeDeckRecord>,
    /// Whether more decks have records than the 50 returned.
    pub truncated: bool,
}

pub fn list_tool() -> Tool {
    Tool::new(
        LIST_NAME,
        "The user's games tracked with the life counter, newest first: each with its id, \
         format, status, starting life, tracked counters and players (seat id, name, life, \
         deck or commander, result). To find the game being played now, pass status \
         \"active\"; the player ids every other life tool takes come from here.",
        input_schema::<ListLifeGamesInput>(),
    )
    .with_title("List life-counter games")
    .with_annotations(read_only("List life-counter games"))
}

pub fn get_tool() -> Tool {
    Tool::new(
        GET_NAME,
        "One tracked game in full: its players with life and every other counter (poison, \
         energy, experience, commander damage per source player), the most recent changes \
         (at most 30, oldest of them first, each with the event_id undo_life_change takes) \
         and a link to the game's page.",
        input_schema::<GetLifeGameInput>(),
    )
    .with_title("Get a life-counter game")
    .with_annotations(read_only("Get a life-counter game"))
}

pub fn records_tool() -> Tool {
    Tool::new(
        RECORDS_NAME,
        "Win/loss record per deck of the user's, from finished tracked games: games, wins, \
         losses, draws, win rate (null when unplayed) and when it was last played. Most-played \
         first, at most 50.",
        input_schema::<GetDeckRecordsInput>(),
    )
    .with_title("Get deck records")
    .with_annotations(read_only("Get deck records"))
}

/// Validate `limit` (1–20, default 10).
fn list_limit(limit: Option<u64>) -> Result<u64, ToolFailure> {
    let limit = limit.unwrap_or(DEFAULT_LIST_LIMIT);
    if !(1..=MAX_LIST_LIMIT).contains(&limit) {
        return Err(ToolFailure::new(format!(
            "limit must be between 1 and {MAX_LIST_LIMIT}"
        )));
    }
    Ok(limit)
}

pub async fn list(
    ctx: &ToolContext<'_>,
    input: ListLifeGamesInput,
) -> Result<ListLifeGamesOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let limit = list_limit(input.limit)?;
    let sessions = list_sessions_for(
        ctx.state,
        ctx.principal.user.id,
        &game,
        input.status.map(LifeGameStatus::slug),
        Some(limit),
    )
    .await?;
    Ok(ListLifeGamesOutput {
        games: sessions
            .into_iter()
            .map(|session| view::game(ctx.links, session))
            .collect(),
    })
}

pub async fn get(
    ctx: &ToolContext<'_>,
    input: GetLifeGameInput,
) -> Result<LifeGameDetail, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let detail = get_session_for(ctx.state, ctx.principal.user.id, &game, input.game_id).await?;
    Ok(view::detail(ctx.links, detail))
}

pub async fn records(
    ctx: &ToolContext<'_>,
    input: GetDeckRecordsInput,
) -> Result<GetDeckRecordsOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let mut records =
        deck_records_for(ctx.state, ctx.principal.user.id, &game, input.deck_id).await?;
    let truncated = records.len() > MAX_RECORDS;
    records.truncate(MAX_RECORDS);
    Ok(GetDeckRecordsOutput { records, truncated })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_limit_is_one_to_twenty_defaulting_to_ten() {
        assert_eq!(list_limit(None).unwrap(), 10);
        assert_eq!(list_limit(Some(1)).unwrap(), 1);
        assert_eq!(list_limit(Some(20)).unwrap(), 20);
        assert!(list_limit(Some(0)).is_err());
        assert!(list_limit(Some(21)).is_err());
    }

    #[test]
    fn status_maps_onto_the_cores_vocabulary() {
        assert_eq!(LifeGameStatus::Active.slug(), "active");
        assert_eq!(LifeGameStatus::Finished.slug(), "finished");
    }
}
