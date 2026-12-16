//! The bounded shapes the league tools answer with, built from the REST cores' DTOs. A league
//! holds at most 64 players and 1000 tables (each up to 12 seats), so one answer carries the
//! roster and standings whole but only the latest rounds ([`DEFAULT_ROUNDS`], or the one round
//! asked for, a page of its tables at a time) and at most [`MAX_MATCHES_SHOWN`] tables, newest
//! kept, and the deck records up to [`MAX_DECK_RECORDS`] — every cut counted. Pure: no I/O,
//! unit-tested below.

use serde::Serialize;

use crate::handlers::tools::leagues::{
    LeagueDeckRecordResponse, LeagueDetail, LeaguePlayerResponse, LeagueResponse,
    LeagueRoundResponse, LeagueStandingResponse,
};
use crate::mcp::dto::Links;

/// Rounds one answer shows when none is asked for: the latest ones.
pub const DEFAULT_ROUNDS: usize = 3;
/// Most tables one answer shows (newest rounds kept first, a cut round's newest tables): also
/// the page size of `get_league`'s `table_page`.
pub const MAX_MATCHES_SHOWN: usize = 100;
/// Most per-deck records one answer shows (most played first).
pub const MAX_DECK_RECORDS: usize = 100;

/// One league's header, with its page.
#[derive(Debug, Serialize)]
pub struct LeagueSummary {
    #[serde(flatten)]
    pub league: LeagueResponse,
    /// An absolute link to the league's page on the site.
    pub url: String,
}

/// One league as an answer: header, roster, standings, the shown rounds and deck records.
#[derive(Debug, Serialize)]
pub struct LeagueView {
    #[serde(flatten)]
    pub league: LeagueSummary,
    pub players: Vec<LeaguePlayerResponse>,
    pub standings: Vec<LeagueStandingResponse>,
    pub rounds: Vec<LeagueRoundResponse>,
    /// Rounds not shown (older than `rounds`, or other than the one asked for).
    #[serde(skip_serializing_if = "is_zero")]
    pub rounds_omitted: usize,
    /// Tables of a shown round not shown (lower-numbered); `round` + `table_page` reach them.
    #[serde(skip_serializing_if = "is_zero")]
    pub matches_omitted: usize,
    pub deck_records: Vec<LeagueDeckRecordResponse>,
    /// Every per-deck record (exact); more than `deck_records` holds when cut.
    pub deck_records_total: usize,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

pub fn summary(links: &Links, league: LeagueResponse) -> LeagueSummary {
    LeagueSummary {
        url: links.league_page(&league.game, league.id),
        league,
    }
}

/// The shown rounds (in order), and how many rounds and tables were left out: `round` alone
/// when asked for (its `table_page`-th [`MAX_MATCHES_SHOWN`] tables counting from the newest),
/// else the latest [`DEFAULT_ROUNDS`] (`table_page` unused); then newest round first until
/// [`MAX_MATCHES_SHOWN`] tables, a round past it cut to its newest tables (counted as tables)
/// and older ones dropped (counted as rounds). A round's tables arrive in table-number order,
/// so the newest (one just added) is never the one cut.
pub fn select_rounds(
    rounds: Vec<LeagueRoundResponse>,
    round: Option<i32>,
    table_page: u32,
) -> (Vec<LeagueRoundResponse>, usize, usize) {
    let total = rounds.len();
    let mut matches_omitted = 0;
    let mut wanted: Vec<LeagueRoundResponse> = match round {
        Some(n) => rounds
            .into_iter()
            .filter(|x| x.round == n)
            .map(|mut r| {
                // Pages before this one are the newer tables: drop them, counted.
                let newer =
                    (table_page.saturating_sub(1) as usize).saturating_mul(MAX_MATCHES_SHOWN);
                let keep = r.matches.len().saturating_sub(newer);
                matches_omitted += r.matches.len() - keep;
                r.matches.truncate(keep);
                r
            })
            .collect(),
        None => {
            let skip = total.saturating_sub(DEFAULT_ROUNDS);
            rounds.into_iter().skip(skip).collect()
        }
    };
    let mut rounds_omitted = total - wanted.len();
    let mut room = MAX_MATCHES_SHOWN;
    let mut kept = Vec::with_capacity(wanted.len());
    while let Some(mut r) = wanted.pop() {
        if room == 0 {
            rounds_omitted += 1;
            continue;
        }
        if r.matches.len() > room {
            let cut = r.matches.len() - room;
            matches_omitted += cut;
            r.matches.drain(..cut);
        }
        room -= r.matches.len();
        kept.push(r);
    }
    kept.reverse();
    (kept, rounds_omitted, matches_omitted)
}

/// The answer for one league, `round` and `table_page` as [`select_rounds`] takes them.
pub fn league(
    links: &Links,
    detail: LeagueDetail,
    round: Option<i32>,
    table_page: u32,
) -> LeagueView {
    let LeagueDetail {
        league,
        players,
        standings,
        rounds,
        decks,
    } = detail;
    let (rounds, rounds_omitted, matches_omitted) = select_rounds(rounds, round, table_page);
    let deck_records_total = decks.len();
    LeagueView {
        league: summary(links, league),
        players,
        standings,
        rounds,
        rounds_omitted,
        matches_omitted,
        deck_records: decks.into_iter().take(MAX_DECK_RECORDS).collect(),
        deck_records_total,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::handlers::tools::leagues::LeagueMatchResponse;

    fn round(n: i32, tables: usize) -> LeagueRoundResponse {
        LeagueRoundResponse {
            round: n,
            matches: (0..tables)
                .map(|t| LeagueMatchResponse {
                    id: n * 1000 + t as i32,
                    round: n,
                    table_number: t as i32 + 1,
                    state: "pending".to_string(),
                    session_id: None,
                    players: Vec::new(),
                })
                .collect(),
        }
    }

    fn numbers(rounds: &[LeagueRoundResponse]) -> Vec<i32> {
        rounds.iter().map(|r| r.round).collect()
    }

    #[test]
    fn the_latest_rounds_are_shown_by_default_and_one_on_request() {
        let all = || (1..=5).map(|n| round(n, 2)).collect::<Vec<_>>();
        let (shown, rounds, tables) = select_rounds(all(), None, 1);
        assert_eq!(numbers(&shown), [3, 4, 5]);
        assert_eq!((rounds, tables), (2, 0));
        let (shown, rounds, tables) = select_rounds(all(), Some(2), 1);
        assert_eq!(numbers(&shown), [2]);
        assert_eq!((rounds, tables), (4, 0));
        let (shown, rounds, _) = select_rounds(all(), Some(9), 1);
        assert!(shown.is_empty());
        assert_eq!(rounds, 5);
        let (shown, rounds, tables) = select_rounds(Vec::new(), None, 1);
        assert!(shown.is_empty());
        assert_eq!((rounds, tables), (0, 0));
    }

    #[test]
    fn the_table_cap_keeps_the_newest_round_first_and_counts_every_cut() {
        // 60 + 60 + 60 tables: the newest round whole, the one before cut to its newest 40,
        // the oldest dropped.
        let (shown, rounds, tables) =
            select_rounds(vec![round(1, 60), round(2, 60), round(3, 60)], None, 1);
        assert_eq!(numbers(&shown), [2, 3]);
        assert_eq!(shown[0].matches.len(), 40);
        assert_eq!(shown[0].matches[0].table_number, 21);
        assert_eq!(shown[0].matches[39].table_number, 60);
        assert_eq!(shown[1].matches.len(), 60);
        assert_eq!(rounds, 1);
        assert_eq!(tables, 20);
        let shown_tables: usize = shown.iter().map(|r| r.matches.len()).sum();
        assert_eq!(shown_tables, MAX_MATCHES_SHOWN);
    }

    fn table_numbers(shown: &[LeagueRoundResponse]) -> Vec<i32> {
        shown[0].matches.iter().map(|m| m.table_number).collect()
    }

    #[test]
    fn a_round_past_the_cap_keeps_its_newest_tables_and_pages_back_to_the_rest() {
        // 250 tables in the latest round (hand-added): by default and on page 1 the newest
        // 100 (151–250), so a table just added is always in the answer.
        for round_arg in [None, Some(2)] {
            let (shown, rounds, tables) =
                select_rounds(vec![round(1, 4), round(2, 250)], round_arg, 1);
            assert_eq!(numbers(&shown), [2]);
            assert_eq!(table_numbers(&shown), (151..=250).collect::<Vec<_>>());
            assert_eq!(tables, 150);
            assert_eq!(rounds, 1);
        }
        // Page 2 the 100 before, page 3 the oldest 50, page 4 nothing; omitted stays exact.
        let page = |p| select_rounds(vec![round(1, 4), round(2, 250)], Some(2), p);
        let (shown, _, tables) = page(2);
        assert_eq!(table_numbers(&shown), (51..=150).collect::<Vec<_>>());
        assert_eq!(tables, 150);
        let (shown, _, tables) = page(3);
        assert_eq!(table_numbers(&shown), (1..=50).collect::<Vec<_>>());
        assert_eq!(tables, 200);
        let (shown, _, tables) = page(4);
        assert!(shown[0].matches.is_empty());
        assert_eq!(tables, 250);
        // `table_page` is unused without `round`.
        let (shown, _, tables) = select_rounds(vec![round(2, 250)], None, 3);
        assert_eq!(table_numbers(&shown), (151..=250).collect::<Vec<_>>());
        assert_eq!(tables, 150);
    }
}
