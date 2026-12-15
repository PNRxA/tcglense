//! The standings and per-deck folds — pure: the league's finished results in, the tables out.
//!
//! Both are **match-driven and derived, never stored**: the caller (`load.rs`) collects the
//! seats of the finished life-counter games linked to this league's matches whose
//! `league_player_id` names one of its members, and these folds turn them into numbers. So a
//! deleted game simply stops counting, a guest seat (no member link) never counts, and nothing
//! here can drift out of step with the games it summarises.
//!
//! Two conventions shared with the life counter's per-deck record: only a win / loss / draw is
//! a game played (a seat with no result never dilutes a rate), and `win_rate` is `null` — never
//! `0` — for a member or deck with no games played.

use std::cmp::Ordering;
use std::collections::HashMap;

use crate::handlers::tools::life::{RESULT_DRAW, RESULT_LOSS, RESULT_WIN};

use super::{LeagueDeckRecordResponse, LeagueStandingResponse};

/// One roster member, as the folds need them.
#[derive(Clone, Debug)]
pub(crate) struct Member {
    pub id: i32,
    pub name: String,
    pub position: i32,
    pub dropped: bool,
}

/// The league's scoring rule. A bye scores `win`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Scoring {
    pub win: i64,
    pub draw: i64,
    pub loss: i64,
}

/// A recorded seat result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    Win,
    Loss,
    Draw,
}

impl Outcome {
    /// The life seat's `result` column; `none` (and any vocabulary this build doesn't know) is
    /// not a game played.
    pub(crate) fn parse(result: &str) -> Option<Self> {
        match result {
            RESULT_WIN => Some(Self::Win),
            RESULT_LOSS => Some(Self::Loss),
            RESULT_DRAW => Some(Self::Draw),
            _ => None,
        }
    }
}

/// What a seat played, resolved for display. A deck that no longer resolves (deleted, or never
/// the owner's) and a commander the catalog no longer holds are both [`Played::Unknown`].
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Played {
    Deck { id: i32, name: String },
    Commander { external_id: String, name: String },
    Unknown,
}

/// One member's result in one finished league game.
#[derive(Clone, Debug)]
pub(crate) struct SeatOutcome {
    pub member_id: i32,
    pub outcome: Outcome,
    pub played: Played,
}

#[derive(Default)]
struct Tally {
    wins: i64,
    losses: i64,
    draws: i64,
}

impl Tally {
    fn add(&mut self, outcome: Outcome) {
        match outcome {
            Outcome::Win => self.wins += 1,
            Outcome::Loss => self.losses += 1,
            Outcome::Draw => self.draws += 1,
        }
    }

    fn played(&self) -> i64 {
        self.wins + self.losses + self.draws
    }

    fn win_rate(&self) -> Option<f64> {
        let played = self.played();
        (played > 0).then(|| self.wins as f64 / played as f64)
    }
}

/// `win_rate` ordered high-first with "no games" below every real rate.
fn rate_key(rate: Option<f64>) -> f64 {
    rate.unwrap_or(-1.0)
}

/// The standings: every member (dropped ones included, flagged), ranked by points, then wins,
/// then win rate, then roster position. Members level on the first three share a rank
/// (standard competition ranking: 1, 1, 3).
pub(crate) fn standings(
    members: &[Member],
    scoring: Scoring,
    outcomes: &[SeatOutcome],
    byes: &HashMap<i32, i64>,
) -> Vec<LeagueStandingResponse> {
    let mut tallies: HashMap<i32, Tally> = HashMap::new();
    for seat in outcomes {
        tallies.entry(seat.member_id).or_default().add(seat.outcome);
    }

    let mut rows: Vec<(i32, LeagueStandingResponse)> = members
        .iter()
        .map(|member| {
            let tally = tallies.remove(&member.id).unwrap_or_default();
            let member_byes = byes.get(&member.id).copied().unwrap_or(0);
            let points = tally.wins * scoring.win
                + tally.draws * scoring.draw
                + tally.losses * scoring.loss
                + member_byes * scoring.win;
            (
                member.position,
                LeagueStandingResponse {
                    league_player_id: member.id,
                    name: member.name.clone(),
                    rank: 0,
                    played: tally.played(),
                    wins: tally.wins,
                    losses: tally.losses,
                    draws: tally.draws,
                    byes: member_byes,
                    points,
                    win_rate: tally.win_rate(),
                    dropped: member.dropped,
                },
            )
        })
        .collect();

    let level = |a: &LeagueStandingResponse, b: &LeagueStandingResponse| -> Ordering {
        b.points
            .cmp(&a.points)
            .then_with(|| b.wins.cmp(&a.wins))
            .then_with(|| {
                rate_key(b.win_rate)
                    .partial_cmp(&rate_key(a.win_rate))
                    .unwrap_or(Ordering::Equal)
            })
    };
    rows.sort_by(|(pa, a), (pb, b)| {
        level(a, b)
            .then_with(|| pa.cmp(pb))
            .then_with(|| a.league_player_id.cmp(&b.league_player_id))
    });

    let mut out: Vec<LeagueStandingResponse> = Vec::with_capacity(rows.len());
    for (index, (_, mut row)) in rows.into_iter().enumerate() {
        row.rank = match out.last() {
            Some(prev) if level(prev, &row) == Ordering::Equal => prev.rank,
            _ => index as i64 + 1,
        };
        out.push(row);
    }
    out
}

/// The per-deck records: one row per (member, what they played), most-played first, then by
/// win rate, then roster position.
pub(crate) fn deck_records(
    members: &[Member],
    outcomes: &[SeatOutcome],
) -> Vec<LeagueDeckRecordResponse> {
    let by_id: HashMap<i32, &Member> = members.iter().map(|m| (m.id, m)).collect();
    let mut tallies: HashMap<(i32, Played), Tally> = HashMap::new();
    for seat in outcomes {
        if !by_id.contains_key(&seat.member_id) {
            continue;
        }
        tallies
            .entry((seat.member_id, seat.played.clone()))
            .or_default()
            .add(seat.outcome);
    }

    let mut rows: Vec<(i32, LeagueDeckRecordResponse)> = tallies
        .into_iter()
        .filter_map(|((member_id, played), tally)| {
            let member = by_id.get(&member_id)?;
            let (deck_id, deck_name, commander_card_id, commander_name) = match played {
                Played::Deck { id, name } => (Some(id), Some(name), None, None),
                Played::Commander { external_id, name } => {
                    (None, None, Some(external_id), Some(name))
                }
                Played::Unknown => (None, None, None, None),
            };
            Some((
                member.position,
                LeagueDeckRecordResponse {
                    league_player_id: member_id,
                    player_name: member.name.clone(),
                    deck_id,
                    deck_name,
                    commander_card_id,
                    commander_name,
                    played: tally.played(),
                    wins: tally.wins,
                    losses: tally.losses,
                    draws: tally.draws,
                    win_rate: tally.win_rate(),
                },
            ))
        })
        .collect();

    rows.sort_by(|(pa, a), (pb, b)| {
        b.played
            .cmp(&a.played)
            .then_with(|| {
                rate_key(b.win_rate)
                    .partial_cmp(&rate_key(a.win_rate))
                    .unwrap_or(Ordering::Equal)
            })
            .then_with(|| pa.cmp(pb))
            .then_with(|| a.deck_name.cmp(&b.deck_name))
            .then_with(|| a.commander_name.cmp(&b.commander_name))
    });
    rows.into_iter().map(|(_, row)| row).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCORING: Scoring = Scoring {
        win: 3,
        draw: 1,
        loss: 0,
    };

    fn member(id: i32, name: &str) -> Member {
        Member {
            id,
            name: name.to_string(),
            position: id,
            dropped: false,
        }
    }

    fn seat(member_id: i32, outcome: Outcome) -> SeatOutcome {
        SeatOutcome {
            member_id,
            outcome,
            played: Played::Unknown,
        }
    }

    fn deck(id: i32, name: &str) -> Played {
        Played::Deck {
            id,
            name: name.to_string(),
        }
    }

    #[test]
    fn points_follow_the_scoring_rule_and_a_bye_scores_a_win() {
        let members = vec![member(1, "Ann"), member(2, "Bo")];
        let outcomes = vec![
            seat(1, Outcome::Win),
            seat(1, Outcome::Draw),
            seat(2, Outcome::Loss),
            seat(2, Outcome::Draw),
        ];
        let byes = HashMap::from([(2, 1)]);
        let table = standings(&members, SCORING, &outcomes, &byes);
        let ann = table.iter().find(|r| r.league_player_id == 1).unwrap();
        let bo = table.iter().find(|r| r.league_player_id == 2).unwrap();
        assert_eq!((ann.points, ann.played, ann.byes), (4, 2, 0));
        // A bye is worth a win's points but is not a game played.
        assert_eq!((bo.points, bo.played, bo.byes), (4, 2, 1));
        assert_eq!(ann.win_rate, Some(0.5));
        assert_eq!(bo.win_rate, Some(0.0));
    }

    #[test]
    fn a_member_with_no_games_has_a_null_win_rate_not_zero() {
        let table = standings(&[member(1, "Ann")], SCORING, &[], &HashMap::new());
        assert_eq!(table[0].played, 0);
        assert_eq!(table[0].win_rate, None);
        assert_eq!(table[0].rank, 1);
    }

    #[test]
    fn ranking_breaks_ties_by_wins_then_rate_and_shares_a_rank_when_level() {
        // 1: W D D L (5 pts, 1 win); 2: W W (6 pts); 3: D D D D D (5 pts, 0 wins);
        // 4: W D L L — 4 pts; 5: same as 4 — level with it, so they share the rank.
        let members: Vec<Member> = (1..=5).map(|id| member(id, "x")).collect();
        let mut outcomes = vec![];
        for o in [Outcome::Win, Outcome::Draw, Outcome::Draw, Outcome::Loss] {
            outcomes.push(seat(1, o));
        }
        outcomes.push(seat(2, Outcome::Win));
        outcomes.push(seat(2, Outcome::Win));
        for _ in 0..5 {
            outcomes.push(seat(3, Outcome::Draw));
        }
        for m in [4, 5] {
            for o in [Outcome::Win, Outcome::Draw, Outcome::Loss, Outcome::Loss] {
                outcomes.push(seat(m, o));
            }
        }
        let table = standings(&members, SCORING, &outcomes, &HashMap::new());
        let order: Vec<(i32, i64)> = table.iter().map(|r| (r.league_player_id, r.rank)).collect();
        // 1 and 3 are level on points; 1 has more wins. 4 and 5 are level on everything, so
        // they share 4th and roster position orders them; the next rank would be 6.
        assert_eq!(order, vec![(2, 1), (1, 2), (3, 3), (4, 4), (5, 4)]);
    }

    #[test]
    fn win_rate_breaks_a_points_and_wins_tie() {
        // Both on one win and 3 points; 2 has played fewer games, so a higher rate.
        let members = vec![member(1, "Ann"), member(2, "Bo")];
        let outcomes = vec![
            seat(1, Outcome::Win),
            seat(1, Outcome::Loss),
            seat(2, Outcome::Win),
        ];
        let table = standings(&members, SCORING, &outcomes, &HashMap::new());
        assert_eq!(table[0].league_player_id, 2);
        assert_eq!((table[0].rank, table[1].rank), (1, 2));
    }

    #[test]
    fn a_seat_without_a_member_link_is_ignored() {
        // Member 99 is not on the roster (a guest seat, or a stale link): no row, no effect.
        let members = vec![member(1, "Ann")];
        let outcomes = vec![seat(1, Outcome::Win), seat(99, Outcome::Win)];
        let table = standings(&members, SCORING, &outcomes, &HashMap::new());
        assert_eq!(table.len(), 1);
        assert_eq!(table[0].wins, 1);
        let decks = deck_records(&members, &outcomes);
        assert_eq!(decks.len(), 1);
        assert_eq!(decks[0].league_player_id, 1);
    }

    #[test]
    fn dropped_members_still_appear_flagged() {
        let mut gone = member(2, "Bo");
        gone.dropped = true;
        let table = standings(
            &[member(1, "Ann"), gone],
            SCORING,
            &[seat(2, Outcome::Win)],
            &HashMap::new(),
        );
        let bo = table.iter().find(|r| r.league_player_id == 2).unwrap();
        assert!(bo.dropped);
        assert_eq!(bo.rank, 1);
    }

    #[test]
    fn deck_records_group_by_member_and_what_was_played() {
        let members = vec![member(1, "Ann"), member(2, "Bo")];
        let outcomes = vec![
            SeatOutcome {
                member_id: 1,
                outcome: Outcome::Win,
                played: deck(10, "Krenko"),
            },
            SeatOutcome {
                member_id: 1,
                outcome: Outcome::Loss,
                played: deck(10, "Krenko"),
            },
            SeatOutcome {
                member_id: 1,
                outcome: Outcome::Win,
                // A deck that no longer resolves was resolved to Unknown by the caller.
                played: Played::Unknown,
            },
            SeatOutcome {
                member_id: 2,
                outcome: Outcome::Win,
                played: Played::Commander {
                    external_id: "abc".to_string(),
                    name: "Atraxa".to_string(),
                },
            },
        ];
        let rows = deck_records(&members, &outcomes);
        assert_eq!(rows.len(), 3);
        // Most-played first.
        assert_eq!(rows[0].deck_id, Some(10));
        assert_eq!((rows[0].played, rows[0].wins, rows[0].losses), (2, 1, 1));
        assert_eq!(rows[0].win_rate, Some(0.5));
        // Then 1-game rows by rate (both 100%) then roster position: Ann's unknown, then Bo.
        assert_eq!(rows[1].league_player_id, 1);
        assert_eq!(rows[1].deck_id, None);
        assert_eq!(rows[1].deck_name, None);
        assert_eq!(rows[1].commander_card_id, None);
        assert_eq!(rows[2].commander_name.as_deref(), Some("Atraxa"));
        assert_eq!(rows[2].commander_card_id.as_deref(), Some("abc"));
    }

    #[test]
    fn outcomes_parse_the_seat_vocabulary() {
        assert_eq!(Outcome::parse("win"), Some(Outcome::Win));
        assert_eq!(Outcome::parse("loss"), Some(Outcome::Loss));
        assert_eq!(Outcome::parse("draw"), Some(Outcome::Draw));
        assert_eq!(Outcome::parse("none"), None);
    }
}
