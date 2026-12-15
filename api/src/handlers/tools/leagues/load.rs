//! The league's one bounded read: every row the detail (and the round generator) needs, in a
//! **fixed number of queries** whatever the league's size — roster, matches, their players,
//! the linked games, those games' seats, then one deck-name and one commander lookup — and the
//! shaping of it into a [`LeagueDetail`].
//!
//! This is also where the two derived facts live, so every reader agrees on them: a match's
//! **state** ([`LeagueData::state_of`]) and the **finished results** the standings fold reads
//! ([`LeagueData::outcomes`]).

use std::collections::{HashMap, HashSet};

use sea_orm::sea_query::JoinType;
use sea_orm::{
    ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter, QueryOrder, QuerySelect, RelationTrait,
};

use crate::entities::prelude::{
    LeagueMatch, LeagueMatchPlayer, LeaguePlayer, LifeSession, LifeSessionPlayer,
};
use crate::entities::{
    league, league_match, league_match_player, league_player, life_session, life_session_player,
};
use crate::error::AppError;
use crate::handlers::tools::life::{
    CommanderRef, STATUS_FINISHED, commanders_by_id, deck_names_by_id,
};

use super::standings::{self, Member, Outcome, Played, Scoring, SeatOutcome};
use super::{
    LeagueDetail, LeagueMatchResponse, LeagueMatchSeatResponse, LeaguePlayerResponse,
    LeagueResponse, LeagueRoundResponse, MATCH_ACTIVE, MATCH_BYE, MATCH_FINISHED, MATCH_PENDING,
};

/// Everything one league's detail is built from.
pub(super) struct LeagueData {
    pub league: league::Model,
    /// The roster, in position order.
    pub members: Vec<league_player::Model>,
    /// Every match, by round then table.
    pub matches: Vec<league_match::Model>,
    /// Each match's players in seat order, keyed by match id.
    pub match_players: HashMap<i32, Vec<league_match_player::Model>>,
    /// The linked games that still exist (and are the owner's), keyed by session id.
    pub sessions: HashMap<i32, life_session::Model>,
    /// Those games' seats in seat order, keyed by session id.
    pub seats: HashMap<i32, Vec<life_session_player::Model>>,
}

/// The deck names and commanders the roster and the linked seats point at, resolved once.
pub(super) struct Refs {
    pub deck_names: HashMap<i32, String>,
    pub commanders: HashMap<i32, CommanderRef>,
}

impl LeagueData {
    /// Load one league's rows (the caller has already proved ownership via `load_league`).
    pub(super) async fn load<C: ConnectionTrait>(
        db: &C,
        league: league::Model,
    ) -> Result<Self, AppError> {
        let members = LeaguePlayer::find()
            .filter(league_player::Column::LeagueId.eq(league.id))
            .order_by_asc(league_player::Column::Position)
            .order_by_asc(league_player::Column::Id)
            .all(db)
            .await?;
        let matches = LeagueMatch::find()
            .filter(league_match::Column::LeagueId.eq(league.id))
            .order_by_asc(league_match::Column::Round)
            .order_by_asc(league_match::Column::TableNumber)
            .order_by_asc(league_match::Column::Id)
            .all(db)
            .await?;
        // Joined through the match rather than `match_id IN (…)`, so the statement stays the
        // same size however many matches the league holds.
        let rows = LeagueMatchPlayer::find()
            .join(
                JoinType::InnerJoin,
                league_match_player::Relation::Match.def(),
            )
            .filter(league_match::Column::LeagueId.eq(league.id))
            .order_by_asc(league_match_player::Column::MatchId)
            .order_by_asc(league_match_player::Column::Position)
            .order_by_asc(league_match_player::Column::Id)
            .all(db)
            .await?;
        let mut match_players: HashMap<i32, Vec<league_match_player::Model>> = HashMap::new();
        for row in rows {
            match_players.entry(row.match_id).or_default().push(row);
        }

        let session_ids: Vec<i32> = matches.iter().filter_map(|m| m.session_id).collect();
        let sessions: HashMap<i32, life_session::Model> = if session_ids.is_empty() {
            HashMap::new()
        } else {
            // Scoped to the owner's games for this game: a link is FK-less, so a game that has
            // been deleted simply isn't found (the match reads as pending again).
            LifeSession::find()
                .filter(life_session::Column::Id.is_in(session_ids))
                .filter(life_session::Column::UserId.eq(league.user_id))
                .filter(life_session::Column::Game.eq(league.game.as_str()))
                .all(db)
                .await?
                .into_iter()
                .map(|s| (s.id, s))
                .collect()
        };
        let mut seats: HashMap<i32, Vec<life_session_player::Model>> = HashMap::new();
        if !sessions.is_empty() {
            let rows = LifeSessionPlayer::find()
                .filter(
                    life_session_player::Column::SessionId
                        .is_in(sessions.keys().copied().collect::<Vec<_>>()),
                )
                .order_by_asc(life_session_player::Column::Position)
                .order_by_asc(life_session_player::Column::Id)
                .all(db)
                .await?;
            for seat in rows {
                seats.entry(seat.session_id).or_default().push(seat);
            }
        }

        Ok(Self {
            league,
            members,
            matches,
            match_players,
            sessions,
            seats,
        })
    }

    /// Resolve every deck and commander the roster defaults and the linked seats name: two
    /// lookups, ownership- and game-scoped, orphan-tolerant.
    pub(super) async fn refs<C: ConnectionTrait>(&self, db: &C) -> Result<Refs, AppError> {
        let all_seats = self.seats.values().flatten();
        let deck_ids: Vec<i32> = self
            .members
            .iter()
            .filter_map(|m| m.deck_id)
            .chain(all_seats.clone().filter_map(|s| s.deck_id))
            .collect();
        let card_ids: Vec<i32> = self
            .members
            .iter()
            .filter_map(|m| m.commander_card_id)
            .chain(all_seats.filter_map(|s| s.commander_card_id))
            .collect();
        Ok(Refs {
            deck_names: deck_names_by_id(db, self.league.user_id, &self.league.game, deck_ids)
                .await?,
            commanders: commanders_by_id(db, &self.league.game, card_ids).await?,
        })
    }

    /// The linked game of a match, if it still exists.
    pub(super) fn session_of(&self, m: &league_match::Model) -> Option<&life_session::Model> {
        m.session_id.and_then(|id| self.sessions.get(&id))
    }

    /// A match's derived state: `bye` (one player), else from its linked game — none (or one
    /// that no longer exists) is `pending`, then `active` / `finished`.
    pub(super) fn state_of(&self, m: &league_match::Model) -> &'static str {
        let players = self.match_players.get(&m.id).map_or(0, Vec::len);
        if players == 1 {
            return MATCH_BYE;
        }
        match self.session_of(m) {
            None => MATCH_PENDING,
            Some(session) if session.status == STATUS_FINISHED => MATCH_FINISHED,
            Some(_) => MATCH_ACTIVE,
        }
    }

    /// The highest round, `0` before the first.
    pub(super) fn latest_round(&self) -> i32 {
        self.matches.iter().map(|m| m.round).max().unwrap_or(0)
    }

    /// The roster as the folds see it.
    pub(super) fn fold_members(&self) -> Vec<Member> {
        self.members
            .iter()
            .map(|m| Member {
                id: m.id,
                name: m.name.clone(),
                position: m.position,
                dropped: m.dropped,
            })
            .collect()
    }

    /// Byes per member.
    pub(super) fn byes(&self) -> HashMap<i32, i64> {
        let mut byes = HashMap::new();
        for m in &self.matches {
            if let Some([only]) = self.match_players.get(&m.id).map(Vec::as_slice) {
                *byes.entry(only.league_player_id).or_insert(0) += 1;
            }
        }
        byes
    }

    /// Every member each member has shared a (non-bye) match with — what pairing avoids.
    pub(super) fn opponents(&self) -> HashMap<i32, HashSet<i32>> {
        let mut out: HashMap<i32, HashSet<i32>> = HashMap::new();
        for players in self.match_players.values() {
            if players.len() < 2 {
                continue;
            }
            for a in players {
                for b in players {
                    if a.league_player_id != b.league_player_id {
                        out.entry(a.league_player_id)
                            .or_default()
                            .insert(b.league_player_id);
                    }
                }
            }
        }
        out
    }

    /// The league's results: every seat of a **finished** linked game whose `league_player_id`
    /// names one of this league's members and that carries a result. A guest seat (no link)
    /// and a link to someone outside the roster count for nothing.
    pub(super) fn outcomes(&self, refs: &Refs) -> Vec<SeatOutcome> {
        let roster: HashSet<i32> = self.members.iter().map(|m| m.id).collect();
        let mut out = Vec::new();
        for m in &self.matches {
            if self.state_of(m) != MATCH_FINISHED {
                continue;
            }
            let Some(session_id) = m.session_id else {
                continue;
            };
            for seat in self.seats.get(&session_id).into_iter().flatten() {
                let Some(member_id) = seat.league_player_id.filter(|id| roster.contains(id)) else {
                    continue;
                };
                let Some(outcome) = Outcome::parse(&seat.result) else {
                    continue;
                };
                out.push(SeatOutcome {
                    member_id,
                    outcome,
                    played: played_by(seat, refs),
                });
            }
        }
        out
    }

    /// The header, with its counts.
    pub(super) fn header(&self) -> LeagueResponse {
        let finished = self
            .matches
            .iter()
            .filter(|m| self.state_of(m) == MATCH_FINISHED)
            .count();
        league_response(
            &self.league,
            Counts {
                players: self.members.len() as i64,
                rounds: i64::from(self.latest_round()),
                matches: self.matches.len() as i64,
                finished_matches: finished as i64,
            },
        )
    }

    /// Shape the whole detail.
    pub(super) fn detail(&self, refs: &Refs) -> LeagueDetail {
        let names: HashMap<i32, &str> = self
            .members
            .iter()
            .map(|m| (m.id, m.name.as_str()))
            .collect();

        let mut rounds: Vec<LeagueRoundResponse> = Vec::new();
        for m in &self.matches {
            let state = self.state_of(m);
            let session = self.session_of(m);
            let seats = session.and_then(|s| self.seats.get(&s.id));
            let players = self
                .match_players
                .get(&m.id)
                .into_iter()
                .flatten()
                .map(|p| {
                    let seat = seats.and_then(|seats| {
                        seats
                            .iter()
                            .find(|s| s.league_player_id == Some(p.league_player_id))
                    });
                    LeagueMatchSeatResponse {
                        league_player_id: p.league_player_id,
                        name: names
                            .get(&p.league_player_id)
                            .map(|n| n.to_string())
                            .unwrap_or_default(),
                        result: seat.map(|s| s.result.clone()),
                        life: seat.map(|s| s.life),
                    }
                })
                .collect();
            let response = LeagueMatchResponse {
                id: m.id,
                round: m.round,
                table_number: m.table_number,
                state: state.to_string(),
                session_id: session.map(|s| s.id),
                players,
            };
            match rounds.last_mut() {
                Some(round) if round.round == m.round => round.matches.push(response),
                _ => rounds.push(LeagueRoundResponse {
                    round: m.round,
                    matches: vec![response],
                }),
            }
        }

        let members = self.fold_members();
        let outcomes = self.outcomes(refs);
        let scoring = Scoring {
            win: i64::from(self.league.win_points),
            draw: i64::from(self.league.draw_points),
            loss: i64::from(self.league.loss_points),
        };
        LeagueDetail {
            league: self.header(),
            players: self
                .members
                .iter()
                .map(|m| member_response(m, refs))
                .collect(),
            standings: standings::standings(&members, scoring, &outcomes, &self.byes()),
            rounds,
            decks: standings::deck_records(&members, &outcomes),
        }
    }
}

/// What a seat played, resolved: its deck if that still resolves, else its commander if the
/// catalog still holds it, else unknown (a deleted deck falls here — never a dangling id).
fn played_by(seat: &life_session_player::Model, refs: &Refs) -> Played {
    if let Some(id) = seat.deck_id {
        return match refs.deck_names.get(&id) {
            Some(name) => Played::Deck {
                id,
                name: name.clone(),
            },
            None => Played::Unknown,
        };
    }
    match seat
        .commander_card_id
        .and_then(|id| refs.commanders.get(&id))
    {
        Some((external_id, name)) => Played::Commander {
            external_id: external_id.clone(),
            name: name.clone(),
        },
        None => Played::Unknown,
    }
}

/// Shape a roster member, resolving their default deck or commander.
pub(super) fn member_response(m: &league_player::Model, refs: &Refs) -> LeaguePlayerResponse {
    let deck_name = m.deck_id.and_then(|id| refs.deck_names.get(&id).cloned());
    let commander = m
        .commander_card_id
        .and_then(|id| refs.commanders.get(&id).cloned());
    let (commander_card_id, commander_name) = match commander {
        Some((external_id, name)) => (Some(external_id), Some(name)),
        None => (None, None),
    };
    LeaguePlayerResponse {
        id: m.id,
        position: m.position,
        name: m.name.clone(),
        // A default that no longer resolves reads as absent rather than dangling.
        deck_id: deck_name.is_some().then_some(m.deck_id).flatten(),
        deck_name,
        commander_card_id,
        commander_name,
        dropped: m.dropped,
    }
}

/// A league's size, for its header.
#[derive(Default, Clone, Copy)]
pub(super) struct Counts {
    pub players: i64,
    pub rounds: i64,
    pub matches: i64,
    pub finished_matches: i64,
}

pub(super) fn league_response(l: &league::Model, counts: Counts) -> LeagueResponse {
    LeagueResponse {
        id: l.id,
        game: l.game.clone(),
        name: l.name.clone(),
        format: l.format.clone(),
        pod_size: l.pod_size,
        starting_life: l.starting_life,
        win_points: l.win_points,
        draw_points: l.draw_points,
        loss_points: l.loss_points,
        status: l.status.clone(),
        player_count: counts.players,
        round_count: counts.rounds,
        match_count: counts.matches,
        finished_match_count: counts.finished_matches,
        created_at: l.created_at,
        updated_at: l.updated_at,
    }
}

/// The full detail of a league the caller has already loaded.
pub(super) async fn league_detail<C: ConnectionTrait>(
    db: &C,
    league: league::Model,
) -> Result<LeagueDetail, AppError> {
    let data = LeagueData::load(db, league).await?;
    let refs = data.refs(db).await?;
    Ok(data.detail(&refs))
}
