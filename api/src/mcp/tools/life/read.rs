//! The three life-counter reads: `list_life_games` (over `list_sessions_for` +
//! `count_sessions_for`), `get_life_game` (over `get_session_for`) and `get_deck_records` (over
//! `deck_records_for`).
//!
//! Each answers one bounded page and says how to reach the rest: the game list pages by
//! `page` (with the exact `total` and `has_more`), a game's history by `history_page`
//! (newest first, so every `event_id` `undo_life_change` takes is reachable), and the deck
//! records by `page`.

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::handlers::tools::life::{
    LifeDeckRecord, STATUS_ACTIVE, STATUS_FINISHED, count_sessions_for, deck_records_for,
    get_session_for, list_sessions_for,
};

use super::super::{ToolContext, ToolFailure, check_range, input_schema, read_only, resolve_game};
use super::view::{self, LifeGame, LifeGameDetail};

pub const LIST_NAME: &str = "list_life_games";
pub const GET_NAME: &str = "get_life_game";
pub const RECORDS_NAME: &str = "get_deck_records";
/// Default / most games `list_life_games` returns per page.
pub const DEFAULT_LIST_LIMIT: u64 = 10;
pub const MAX_LIST_LIMIT: u64 = 20;
/// Highest `list_life_games` page (200,000 games at the largest `limit`).
pub const MAX_LIST_PAGE: u32 = 10_000;
/// Highest `get_life_game` `history_page` (300,000 changes at 30 a page).
pub const MAX_HISTORY_PAGE: u32 = 10_000;
/// Most deck records `get_deck_records` returns per page.
pub const MAX_RECORDS: usize = 50;
/// Highest `get_deck_records` page (50,000 decks).
pub const MAX_RECORDS_PAGE: u32 = 1_000;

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
    /// How many games per page, newest first: 1–20, default 10.
    #[serde(default)]
    #[schemars(range(min = 1, max = 20))]
    #[schemars(with = "u64")]
    pub limit: Option<u64>,
    /// Which page of `limit` games (1-based, default 1 = the newest); later pages are older.
    #[schemars(range(min = 1, max = MAX_LIST_PAGE))]
    #[serde(default)]
    #[schemars(with = "u32")]
    pub page: Option<u32>,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ListLifeGamesOutput {
    pub games: Vec<LifeGame>,
    pub page: u32,
    /// How many games match `status` in all (exact).
    pub total: u64,
    /// Whether a later (older) `page` has more.
    pub has_more: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct GetLifeGameInput {
    /// The tracked game's `id` (from list_life_games).
    pub game_id: i32,
    /// Which page of the change history (1-based, default 1 = the 30 most recent changes;
    /// 2 = the 30 before those, …). Keep asking for the next page while
    /// `history_truncated` is true to reach older changes.
    #[schemars(range(min = 1, max = MAX_HISTORY_PAGE))]
    #[serde(default)]
    #[schemars(with = "u32")]
    pub history_page: Option<u32>,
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
    /// Which page of 50 records (1-based, default 1 = the most-played decks).
    #[schemars(range(min = 1, max = MAX_RECORDS_PAGE))]
    #[serde(default)]
    #[schemars(with = "u32")]
    pub page: Option<u32>,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct GetDeckRecordsOutput {
    pub records: Vec<LifeDeckRecord>,
    pub page: u32,
    /// How many decks have a record in all (exact).
    pub total: usize,
    /// Whether a later `page` has more.
    pub has_more: bool,
}

pub fn list_tool() -> Tool {
    Tool::new(
        LIST_NAME,
        "The user's games tracked with the life counter, newest first, a page at a time (the \
         exact `total` and `has_more`; ask for the next `page` for older games): each with its \
         id, format, status, starting life, tracked counters and players (seat id, name, life, \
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
         energy, experience, commander damage per source player), one page of its changes \
         (the 30 most recent by default, oldest of them first, each with the event_id \
         undo_life_change takes; `history_total` counts them all and `history_truncated` says \
         older ones exist — pass the next `history_page` to read them) and a link to the \
         game's page.",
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
         first, 50 a page (the exact `total` and `has_more`; ask for the next `page`).",
        input_schema::<GetDeckRecordsInput>(),
    )
    .with_title("Get deck records")
    .with_annotations(read_only("Get deck records"))
}

/// Validate `limit` (1–20, default 10).
fn list_limit(limit: Option<u64>) -> Result<u64, ToolFailure> {
    let limit = check_range("limit", limit.unwrap_or(DEFAULT_LIST_LIMIT), MAX_LIST_LIMIT)?;
    Ok(limit)
}

/// Validate a 1-based page argument named `field` (default 1, at most `max`).
fn page_arg(field: &str, page: Option<u32>, max: u32) -> Result<u32, ToolFailure> {
    check_range(field, page.unwrap_or(1), max)
}

/// The rows `page` skips: every earlier page of `per_page`.
fn offset_of(page: u32, per_page: u64) -> u64 {
    u64::from(page.saturating_sub(1)).saturating_mul(per_page)
}

pub async fn list(
    ctx: &ToolContext<'_>,
    input: ListLifeGamesInput,
) -> Result<ListLifeGamesOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let limit = list_limit(input.limit)?;
    let page = page_arg("page", input.page, MAX_LIST_PAGE)?;
    let status = input.status.map(LifeGameStatus::slug);
    let user_id = ctx.principal.user.id;
    let offset = offset_of(page, limit);
    let sessions =
        list_sessions_for(ctx.state, user_id, &game, status, Some(limit), offset).await?;
    let total = count_sessions_for(ctx.state, user_id, &game, status).await?;
    let has_more = offset.saturating_add(sessions.len() as u64) < total;
    Ok(ListLifeGamesOutput {
        games: sessions
            .into_iter()
            .map(|session| view::game(ctx.links, session))
            .collect(),
        page,
        total,
        has_more,
    })
}

pub async fn get(
    ctx: &ToolContext<'_>,
    input: GetLifeGameInput,
) -> Result<LifeGameDetail, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let history_page = page_arg("history_page", input.history_page, MAX_HISTORY_PAGE)?;
    let detail = get_session_for(ctx.state, ctx.principal.user.id, &game, input.game_id).await?;
    Ok(view::detail_page(ctx.links, detail, history_page))
}

/// One page of the (most-played-first) records, with the exact total and whether more follow.
fn records_page(records: Vec<LifeDeckRecord>, page: u32) -> GetDeckRecordsOutput {
    let total = records.len();
    let start = usize::try_from(offset_of(page, MAX_RECORDS as u64)).unwrap_or(usize::MAX);
    let records: Vec<LifeDeckRecord> = records.into_iter().skip(start).take(MAX_RECORDS).collect();
    GetDeckRecordsOutput {
        has_more: start.saturating_add(records.len()) < total,
        records,
        page,
        total,
    }
}

pub async fn records(
    ctx: &ToolContext<'_>,
    input: GetDeckRecordsInput,
) -> Result<GetDeckRecordsOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let page = page_arg("page", input.page, MAX_RECORDS_PAGE)?;
    let records = deck_records_for(ctx.state, ctx.principal.user.id, &game, input.deck_id).await?;
    Ok(records_page(records, page))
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
    fn every_page_argument_is_one_based_bounded_and_named_in_its_refusal() {
        for (field, max) in [
            ("page", MAX_LIST_PAGE),
            ("history_page", MAX_HISTORY_PAGE),
            ("page", MAX_RECORDS_PAGE),
        ] {
            assert_eq!(page_arg(field, None, max).unwrap(), 1);
            assert_eq!(page_arg(field, Some(max), max).unwrap(), max);
            for bad in [0, max + 1] {
                let message = page_arg(field, Some(bad), max).unwrap_err().0;
                assert_eq!(message, format!("{field} must be between 1 and {max}"));
            }
        }
    }

    #[test]
    fn a_page_skips_every_earlier_page() {
        assert_eq!(offset_of(1, 20), 0);
        assert_eq!(offset_of(2, 20), 20);
        assert_eq!(offset_of(3, 10), 20);
        assert_eq!(offset_of(MAX_LIST_PAGE, MAX_LIST_LIMIT), 199_980);
    }

    fn record(deck_id: i32) -> LifeDeckRecord {
        LifeDeckRecord {
            deck_id,
            deck_name: format!("Deck {deck_id}"),
            games: 1,
            wins: 1,
            losses: 0,
            draws: 0,
            win_rate: Some(1.0),
            last_played_at: None,
        }
    }

    #[test]
    fn deck_records_page_past_fifty_with_an_exact_total() {
        let all = || (1..=120).map(record).collect::<Vec<_>>();
        let ids = |out: &GetDeckRecordsOutput| -> Vec<i32> {
            out.records.iter().map(|r| r.deck_id).collect()
        };

        let first = records_page(all(), 1);
        assert_eq!(ids(&first), (1..=50).collect::<Vec<_>>());
        assert_eq!((first.total, first.has_more, first.page), (120, true, 1));

        let second = records_page(all(), 2);
        assert_eq!(ids(&second), (51..=100).collect::<Vec<_>>());
        assert!(second.has_more);

        let last = records_page(all(), 3);
        assert_eq!(ids(&last), (101..=120).collect::<Vec<_>>());
        assert_eq!((last.total, last.has_more), (120, false));

        let past = records_page(all(), 4);
        assert!(past.records.is_empty());
        assert_eq!((past.total, past.has_more), (120, false));

        let none = records_page(Vec::new(), 1);
        assert_eq!((none.total, none.has_more), (0, false));
    }

    #[test]
    fn status_maps_onto_the_cores_vocabulary() {
        assert_eq!(LifeGameStatus::Active.slug(), "active");
        assert_eq!(LifeGameStatus::Finished.slug(), "finished");
    }
}
