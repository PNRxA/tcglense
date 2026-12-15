//! The two league reads: `list_leagues` (over `list_leagues_for`, paged here — at most 200
//! leagues exist per game) and `get_league` (over `get_league_for`, bounded by
//! [`super::view`]).

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::handlers::tools::leagues::{MAX_MATCHES, MAX_ROUNDS, get_league_for, list_leagues_for};

use super::super::{ToolContext, ToolFailure, check_range, input_schema, read_only, resolve_game};
use super::view::{self, LeagueSummary, LeagueView};

pub const LIST_NAME: &str = "list_leagues";
pub const GET_NAME: &str = "get_league";
/// Leagues `list_leagues` returns per page.
pub const LIST_PAGE_SIZE: usize = 25;
/// Highest `list_leagues` page (the core's 200 leagues per game, at 25 a page).
pub const MAX_LIST_PAGE: u32 = 8;
/// Highest `get_league` `table_page` (the core's 1000 tables, at 100 a page).
pub const MAX_TABLE_PAGE: u32 = (MAX_MATCHES / view::MAX_MATCHES_SHOWN) as u32;

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct ListLeaguesInput {
    #[schemars(range(min = 1, max = MAX_LIST_PAGE))]
    #[serde(default)]
    #[schemars(with = "u32")]
    pub page: Option<u32>,
    /// Default "mtg", the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ListLeaguesOutput {
    pub leagues: Vec<LeagueSummary>,
    pub page: u32,
    pub total: usize,
    pub has_more: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct GetLeagueInput {
    /// The league's `id` (list_leagues).
    pub league_id: i32,
    /// Show this round only; default the latest 3.
    #[serde(default)]
    #[schemars(range(min = 1, max = MAX_ROUNDS))]
    #[schemars(with = "i32")]
    pub round: Option<i32>,
    /// With `round`: 100 of its tables a page, page 1 the newest.
    #[serde(default)]
    #[schemars(range(min = 1, max = MAX_TABLE_PAGE))]
    #[schemars(with = "u32")]
    pub table_page: Option<u32>,
    /// Default "mtg", the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

pub fn list_tool() -> Tool {
    Tool::new(
        LIST_NAME,
        "The user's leagues and pods (each a roster playing rounds of life-counter games), \
         newest first, 25 a page; the league_id the other league tools take comes from here.",
        input_schema::<ListLeaguesInput>(),
    )
    .with_title("List leagues")
    .with_annotations(read_only("List leagues"))
}

pub fn get_tool() -> Tool {
    Tool::new(
        GET_NAME,
        "One league: settings, players (`id` = the player_id league tools take), standings \
         (from finished games only; a bye scores a win, not a game played), rounds of tables \
         (`id` = match_id; state bye, pending, active or finished; session_id = the life \
         game_id) and records per deck. At most 100 tables, newest kept; rounds_omitted / \
         matches_omitted count the rest.",
        input_schema::<GetLeagueInput>(),
    )
    .with_title("Get a league")
    .with_annotations(read_only("Get a league"))
}

/// One page of the (newest-first) leagues, with the exact total.
fn page_of(leagues: Vec<LeagueSummary>, page: u32) -> ListLeaguesOutput {
    let total = leagues.len();
    let start = (page.saturating_sub(1) as usize).saturating_mul(LIST_PAGE_SIZE);
    let leagues: Vec<LeagueSummary> = leagues
        .into_iter()
        .skip(start)
        .take(LIST_PAGE_SIZE)
        .collect();
    ListLeaguesOutput {
        has_more: start.saturating_add(leagues.len()) < total,
        leagues,
        page,
        total,
    }
}

pub async fn list(
    ctx: &ToolContext<'_>,
    input: ListLeaguesInput,
) -> Result<ListLeaguesOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let page = check_range("page", input.page.unwrap_or(1), MAX_LIST_PAGE)?;
    let leagues = list_leagues_for(ctx.state, ctx.principal.user.id, &game).await?;
    Ok(page_of(
        leagues
            .into_iter()
            .map(|league| view::summary(ctx.links, league))
            .collect(),
        page,
    ))
}

/// Validate an optional round argument (`1..=MAX_ROUNDS`).
pub(super) fn round_arg(round: Option<i32>) -> Result<Option<i32>, ToolFailure> {
    round
        .map(|r| check_range("round", r, MAX_ROUNDS))
        .transpose()
}

/// Validate `table_page` (`1..=MAX_TABLE_PAGE`, only with a `round`); default 1.
fn table_page_arg(table_page: Option<u32>, round: Option<i32>) -> Result<u32, ToolFailure> {
    match (table_page, round) {
        (None, _) => Ok(1),
        (Some(_), None) => Err(ToolFailure::new("`table_page` applies only with `round`")),
        (Some(p), Some(_)) => check_range("table_page", p, MAX_TABLE_PAGE),
    }
}

pub async fn get(ctx: &ToolContext<'_>, input: GetLeagueInput) -> Result<LeagueView, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let round = round_arg(input.round)?;
    let table_page = table_page_arg(input.table_page, round)?;
    let detail = get_league_for(ctx.state, ctx.principal.user.id, &game, input.league_id).await?;
    Ok(view::league(ctx.links, detail, round, table_page))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounds_are_one_to_the_league_cap() {
        assert_eq!(round_arg(None).unwrap(), None);
        assert_eq!(round_arg(Some(1)).unwrap(), Some(1));
        assert_eq!(round_arg(Some(MAX_ROUNDS)).unwrap(), Some(MAX_ROUNDS));
        for bad in [0, MAX_ROUNDS + 1] {
            assert_eq!(
                round_arg(Some(bad)).unwrap_err().0,
                format!("round must be between 1 and {MAX_ROUNDS}")
            );
        }
    }

    #[test]
    fn a_table_page_needs_a_round_and_stays_in_range() {
        assert_eq!(MAX_TABLE_PAGE, 10);
        assert_eq!(table_page_arg(None, None).unwrap(), 1);
        assert_eq!(table_page_arg(None, Some(2)).unwrap(), 1);
        assert_eq!(table_page_arg(Some(10), Some(2)).unwrap(), 10);
        assert_eq!(
            table_page_arg(Some(2), None).unwrap_err().0,
            "`table_page` applies only with `round`"
        );
        for bad in [0, MAX_TABLE_PAGE + 1] {
            assert_eq!(
                table_page_arg(Some(bad), Some(1)).unwrap_err().0,
                format!("table_page must be between 1 and {MAX_TABLE_PAGE}")
            );
        }
    }

    #[test]
    fn the_list_pages_by_twenty_five_with_an_exact_total() {
        assert_eq!(MAX_LIST_PAGE as usize * LIST_PAGE_SIZE, 200);
        let links = crate::mcp::dto::Links::new("https://cards.example");
        let all = || {
            (1..=60)
                .map(|id| view::summary(&links, sample(id)))
                .collect::<Vec<_>>()
        };
        let first = page_of(all(), 1);
        assert_eq!(first.leagues.len(), 25);
        assert_eq!((first.total, first.has_more), (60, true));
        assert_eq!(
            first.leagues[0].url,
            "https://cards.example/tools/mtg/leagues/1"
        );
        let last = page_of(all(), 3);
        assert_eq!(last.leagues.len(), 10);
        assert!(!last.has_more);
        let past = page_of(all(), 4);
        assert!(past.leagues.is_empty());
        assert!(!past.has_more);
    }

    fn sample(id: i32) -> crate::handlers::tools::leagues::LeagueResponse {
        crate::handlers::tools::leagues::LeagueResponse {
            id,
            game: "mtg".to_string(),
            name: format!("League {id}"),
            format: None,
            pod_size: 4,
            starting_life: 40,
            win_points: 3,
            draw_points: 1,
            loss_points: 0,
            status: "active".to_string(),
            player_count: 0,
            round_count: 0,
            match_count: 0,
            finished_match_count: 0,
            created_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
        }
    }
}
