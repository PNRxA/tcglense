//! Authenticated, per-user **leagues** — a pod or league-night tracker on top of the life
//! counter.
//!
//! `/api/tools/{game}/leagues/...`. A *league* holds a roster ([`league_player`]), rounds of
//! pairings ([`league_match`], one pod per row, its players in [`league_match_player`]) and —
//! derived, never stored — standings and per-deck win rates. The results come from the
//! **life counter**: a match is started as (or attached to) a tracked game, its seats carry the
//! roster member sitting there (`life_session_players.league_player_id`), and the finished
//! game's seat results are what the standings fold reads.
//!
//! Single-owner like a tracked game: a member and a match have **no `user_id`**, so every route
//! calls [`load_league`] (a write: [`begin_league_write`]) first and a league that isn't the caller's — or a member / match that
//! isn't in it — is a **404, not a 403**.
//!
//! Invariants worth keeping (the full list is `docs/invariants.md` → "Tools: leagues"):
//!
//! - **Standings are match-driven and derived.** Fold over the league's matches → their
//!   finished games → seats linked to a member ([`standings`]); nothing is stored, so deleting
//!   a game just removes its contribution. `win_rate` is `null`, never `0`, with no games.
//! - **A match's state is derived** from its linked game: a bye (one player), pending (no game,
//!   or a game that no longer exists — orphan-tolerant), active, finished.
//! - **`league_player_id` is written only here** — at start (a new game) and at attach (an
//!   existing one, possibly finished: the one deliberate write to a finished game's seats, and
//!   only of this metadata, never life or result). Life-seat routes never set it and a rematch
//!   never copies it.
//! - **A life session is never deleted from here.** Deleting a match or a league clears the
//!   seat links it made and leaves the games alone.
//! - **Pairing is drawn by the server** ([`pairing`]) from the engine's RNG, never supplied.
//! - **Every write locks the league row first, then decides** ([`begin_league_write`]): every
//!   gate is read through the transaction that holds the lock, never on `state.db` before it.
//!
//! Every route is in the router's `private` group ([`AuthUser`] reads / [`WritableUser`]
//! writes, `Cache-Control: no-store`, per-user rate limited, the General class).
//!
//! [`AuthUser`]: crate::auth::extractor::AuthUser
//! [`WritableUser`]: crate::auth::extractor::WritableUser
//! [`league_player`]: crate::entities::league_player
//! [`league_match`]: crate::entities::league_match
//! [`league_match_player`]: crate::entities::league_match_player

use sea_orm::prelude::DateTimeUtc;
use sea_orm::{
    ColumnTrait, ConnectionTrait, DatabaseConnection, DatabaseTransaction, EntityTrait,
    QueryFilter, TransactionTrait,
};
use serde::{Deserialize, Deserializer, Serialize};

use crate::entities::prelude::{League, LeagueMatch, LeaguePlayer};
use crate::entities::{league, league_match, league_player};
use crate::error::AppError;
use crate::handlers::tools::life::{LifeLeagueRef, LifeSessionDetail, MAX_PLAYERS};

mod load;
mod matches;
pub(crate) mod pairing;
mod players;
mod read;
pub(crate) mod standings;
mod write;

pub use matches::{attach_match, create_match, create_round, delete_match, start_match};
pub use players::{add_league_player, remove_league_player, update_league_player};
pub use read::{get_league, list_leagues};
pub use write::{create_league, delete_league, update_league};

// The in-process cores behind the REST handlers (no MCP tools ride them yet).
#[allow(unused_imports)]
pub(crate) use matches::{
    attach_match_for, create_match_for, create_round_for, delete_match_for, start_match_for,
};
#[allow(unused_imports)]
pub(crate) use players::{
    add_league_player_for, remove_league_player_for, update_league_player_for,
};
#[allow(unused_imports)]
pub(crate) use read::{get_league_for, list_leagues_for};
#[allow(unused_imports)]
pub(crate) use write::{create_league_for, delete_league_for, update_league_for};

// The `#[utoipa::path]`-generated route metadata structs, re-exported so
// `crate::openapi::ApiDoc` can name them at `crate::handlers::tools::leagues::__path_<fn>`.
pub use matches::{
    __path_attach_match, __path_create_match, __path_create_round, __path_delete_match,
    __path_start_match,
};
pub use players::{
    __path_add_league_player, __path_remove_league_player, __path_update_league_player,
};
pub use read::{__path_get_league, __path_list_leagues};
pub use write::{__path_create_league, __path_delete_league, __path_update_league};

// ---------- Vocabularies ----------

/// A league still being played: roster, rounds and matches accept writes.
pub(crate) const LEAGUE_ACTIVE: &str = "active";
/// A closed league — reads only, until a `PATCH` sets it back to `active`.
pub(crate) const LEAGUE_FINISHED: &str = "finished";

/// Derived match states (never stored).
pub(crate) const MATCH_BYE: &str = "bye";
pub(crate) const MATCH_PENDING: &str = "pending";
pub(crate) const MATCH_ACTIVE: &str = "active";
pub(crate) const MATCH_FINISHED: &str = "finished";

// ---------- Limits ----------

/// Leagues per `(user, game)`.
const MAX_LEAGUES_PER_GAME: u64 = 200;
/// Roster members per league.
pub(crate) const MAX_ROSTER: usize = 64;
/// Rounds per league.
pub(crate) const MAX_ROUNDS: i32 = 100;
/// Matches per league (byes included).
pub(crate) const MAX_MATCHES: usize = 1_000;
/// Table size bounds — a pod of one is a bye, never a target, and the top is the life
/// counter's seat cap, since every pod is played as one tracked game.
pub(crate) const MIN_POD_SIZE: i32 = 2;
pub(crate) const MAX_POD_SIZE: usize = MAX_PLAYERS;
/// Points per result.
const MAX_POINTS: i32 = 100;

const MAX_LEAGUE_NAME: usize = 200;
const MAX_FORMAT: usize = 50;
/// A member's name becomes a life seat's name, so it shares the seat's bound.
const MAX_PLAYER_NAME: usize = 60;

const DEFAULT_POD_SIZE: i32 = 4;
const DEFAULT_STARTING_LIFE: i32 = 40;
const DEFAULT_WIN_POINTS: i32 = 3;
const DEFAULT_DRAW_POINTS: i32 = 1;
const DEFAULT_LOSS_POINTS: i32 = 0;

// ---------- Response DTOs ----------

/// A league's header plus its size — what the list returns and the detail opens with.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, rename = "League"))]
pub struct LeagueResponse {
    pub id: i32,
    /// Game slug — carried so a client holding a bare league can build its links.
    pub game: String,
    pub name: String,
    pub format: Option<String>,
    /// The table size pairing aims for (`2..=12`).
    pub pod_size: i32,
    /// The life total a match's game starts on.
    pub starting_life: i32,
    pub win_points: i32,
    pub draw_points: i32,
    pub loss_points: i32,
    /// `active` or `finished`. A finished league refuses roster, round and match writes.
    pub status: String,
    /// Roster size, dropped members included.
    pub player_count: i64,
    /// The highest round number, `0` before the first round.
    pub round_count: i64,
    /// Matches across every round, byes included.
    pub match_count: i64,
    /// Matches whose linked game is finished.
    pub finished_match_count: i64,
    #[schema(value_type = String, format = DateTime)]
    pub created_at: DateTimeUtc,
    #[schema(value_type = String, format = DateTime)]
    pub updated_at: DateTimeUtc,
}

/// One roster member.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, rename = "LeaguePlayer"))]
pub struct LeaguePlayerResponse {
    pub id: i32,
    /// Roster order, 0-based.
    pub position: i32,
    pub name: String,
    /// The member's default deck (what a started match seats them with), or null. A deck the
    /// owner has since deleted reads as null.
    pub deck_id: Option<i32>,
    pub deck_name: Option<String>,
    /// The default commander's **external** card id — the alternative to a deck — or null.
    pub commander_card_id: Option<String>,
    pub commander_name: Option<String>,
    /// A dropped member keeps their record but is skipped by pairing.
    pub dropped: bool,
}

/// One row of the standings.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, rename = "LeagueStanding"))]
pub struct LeagueStandingResponse {
    pub league_player_id: i32,
    pub name: String,
    /// 1-based; members level on points, wins and win rate share a rank (1, 1, 3).
    pub rank: i64,
    /// Finished games with a result. Byes are not games played.
    pub played: i64,
    pub wins: i64,
    pub losses: i64,
    pub draws: i64,
    pub byes: i64,
    /// `wins·win_points + draws·draw_points + losses·loss_points + byes·win_points`.
    pub points: i64,
    /// `wins / played` in `0.0..=1.0`, or null with no games played — never `0` for "no games".
    pub win_rate: Option<f64>,
    pub dropped: bool,
}

/// One member's place at a match.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, rename = "LeagueMatchSeat"))]
pub struct LeagueMatchSeatResponse {
    pub league_player_id: i32,
    pub name: String,
    /// `none` / `win` / `loss` / `draw` from the member's seat in the linked game; null for a
    /// pending match or a bye (or a member whose seat has left the game).
    pub result: Option<String>,
    /// The member's current life in the linked game; null when there is no seat to read.
    pub life: Option<i32>,
}

/// One pod in a round.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, rename = "LeagueMatch"))]
pub struct LeagueMatchResponse {
    pub id: i32,
    pub round: i32,
    pub table_number: i32,
    /// `bye` (one player), `pending` (no game yet, or its game was deleted), `active` or
    /// `finished` — derived from the linked game, never stored.
    pub state: String,
    /// The linked life-counter game, or null (pending, or a deleted game).
    pub session_id: Option<i32>,
    /// The paired members, in seat order.
    pub players: Vec<LeagueMatchSeatResponse>,
}

/// One round's pods, in table order.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, rename = "LeagueRound"))]
pub struct LeagueRoundResponse {
    pub round: i32,
    pub matches: Vec<LeagueMatchResponse>,
}

/// A member's record with one deck (or commander) across the league's finished games.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, rename = "LeagueDeckRecord"))]
pub struct LeagueDeckRecordResponse {
    pub league_player_id: i32,
    pub player_name: String,
    /// The deck the seat played, or null (a commander, or unknown — including a deleted deck).
    pub deck_id: Option<i32>,
    pub deck_name: Option<String>,
    /// The commander's **external** card id when the seat named a commander instead.
    pub commander_card_id: Option<String>,
    pub commander_name: Option<String>,
    pub played: i64,
    pub wins: i64,
    pub losses: i64,
    pub draws: i64,
    /// `wins / played`, or null with no games played.
    pub win_rate: Option<f64>,
}

/// One league in full — what the detail read returns and every write (bar start and delete)
/// echoes. Bounded (≤ 64 members, ≤ 1000 matches), and read in a fixed number of queries.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct LeagueDetail {
    pub league: LeagueResponse,
    /// The roster in position order.
    pub players: Vec<LeaguePlayerResponse>,
    /// Ranked, every member included (dropped ones flagged).
    pub standings: Vec<LeagueStandingResponse>,
    /// Rounds in order, each with its matches in table order.
    pub rounds: Vec<LeagueRoundResponse>,
    /// Per-member, per-deck records, most-played first.
    pub decks: Vec<LeagueDeckRecordResponse>,
}

/// What starting a match answers: the new life-counter game (to navigate to) and the league.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct LeagueMatchStarted {
    pub session: LifeSessionDetail,
    pub league: LeagueDetail,
}

// ---------- Request DTOs ----------

/// Body of `POST /api/tools/{game}/leagues`. Everything but `name` has a default: pod size 4,
/// 40 life, 3/1/0 points.
#[derive(Debug, Default, Deserialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct CreateLeagueRequest {
    pub name: String,
    #[serde(default)]
    pub format: Option<String>,
    /// `2..=12`.
    #[serde(default)]
    pub pod_size: Option<i32>,
    #[serde(default)]
    pub starting_life: Option<i32>,
    /// `0..=100` each.
    #[serde(default)]
    pub win_points: Option<i32>,
    #[serde(default)]
    pub draw_points: Option<i32>,
    #[serde(default)]
    pub loss_points: Option<i32>,
    /// An initial roster, by name (unique case-insensitively, at most 64).
    #[serde(default)]
    pub players: Vec<String>,
}

/// Body of `PATCH /api/tools/{game}/leagues/{league_id}`. Each field is optional (absent =
/// unchanged); a blank `format` clears it. `status` `finished` closes the league, `active`
/// reopens it.
#[derive(Debug, Default, Deserialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct UpdateLeagueRequest {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub format: Option<String>,
    #[serde(default)]
    pub pod_size: Option<i32>,
    #[serde(default)]
    pub starting_life: Option<i32>,
    #[serde(default)]
    pub win_points: Option<i32>,
    #[serde(default)]
    pub draw_points: Option<i32>,
    #[serde(default)]
    pub loss_points: Option<i32>,
    #[serde(default)]
    pub status: Option<String>,
}

/// Body of `POST …/leagues/{league_id}/players`: a new roster member, optionally with a
/// default deck **or** commander (both is a `422`).
#[derive(Debug, Default, Deserialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct AddLeaguePlayerRequest {
    pub name: String,
    /// One of the caller's decks for the game (else `404`).
    #[serde(default)]
    pub deck_id: Option<i32>,
    /// A commander's **external** card id (else `404`).
    #[serde(default)]
    pub commander_card_id: Option<String>,
}

/// Body of `PATCH …/leagues/{league_id}/players/{player_id}`. Each field is optional (absent =
/// unchanged). `deck_id` / `commander_card_id` take `null` to unlink; linking one clears the
/// other unless the request names both (which is a `422`).
#[derive(Debug, Default, Deserialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct UpdateLeaguePlayerRequest {
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub name: Option<String>,
    #[serde(default)]
    #[schema(value_type = Option<i32>)]
    #[cfg_attr(test, ts(as = "Option<i32>", optional = nullable))]
    pub deck_id: Patch<i32>,
    #[serde(default)]
    #[schema(value_type = Option<String>)]
    #[cfg_attr(test, ts(as = "Option<String>", optional = nullable))]
    pub commander_card_id: Patch<String>,
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub dropped: Option<bool>,
}

/// Body of `POST …/leagues/{league_id}/rounds`: draw the next round.
#[derive(Debug, Default, Deserialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct CreateLeagueRoundRequest {
    /// `swiss` (default — like scores meet, ties at random) or `random`.
    #[serde(default)]
    pub method: Option<String>,
    /// Overrides the league's pod size for this round only (`2..=12`).
    #[serde(default)]
    pub pod_size: Option<i32>,
}

/// Body of `POST …/leagues/{league_id}/matches`: pair members by hand.
#[derive(Debug, Default, Deserialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct CreateLeagueMatchRequest {
    /// 1 (a bye) to 12 distinct members of this league, in seat order.
    pub player_ids: Vec<i32>,
    /// The round to file it under; absent = the latest round (round 1 if none).
    #[serde(default)]
    pub round: Option<i32>,
}

/// Body of `POST …/leagues/{league_id}/matches/attach`: turn an existing life-counter game into
/// a league match.
#[derive(Debug, Default, Deserialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct AttachLeagueMatchRequest {
    /// One of the caller's tracked games for this game (else `404`), active or finished, in no
    /// match yet (else `409`).
    pub session_id: i32,
    /// The round to file it under; absent = the latest round (round 1 if none).
    #[serde(default)]
    pub round: Option<i32>,
}

/// A PATCH field that can be cleared: absent leaves it alone, `null` clears it, a value sets
/// it. (`Option<T>` alone can't tell absent from `null` — both deserialize to `None`.)
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub enum Patch<T> {
    #[default]
    Absent,
    Null,
    Value(T),
}

impl<T> Patch<T> {
    /// `None` when absent, else the new value (`Some(None)` for a clear).
    pub(crate) fn into_change(self) -> Option<Option<T>> {
        match self {
            Self::Absent => None,
            Self::Null => Some(None),
            Self::Value(value) => Some(Some(value)),
        }
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Patch<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // Only called for a key that is present (`#[serde(default)]` covers absent).
        Ok(match Option::<T>::deserialize(deserializer)? {
            Some(value) => Self::Value(value),
            None => Self::Null,
        })
    }
}

// ---------- Shared helpers ----------

/// Load a league by id, proving it belongs to `user_id` for `game`. Unknown, another user's, or
/// another game's league is a **404** (never 403) — no existence oracle over league ids.
pub(crate) async fn load_league<C: ConnectionTrait>(
    db: &C,
    user_id: i32,
    game: &str,
    league_id: i32,
) -> Result<league::Model, AppError> {
    League::find_by_id(league_id)
        .filter(league::Column::UserId.eq(user_id))
        .filter(league::Column::Game.eq(game))
        .one(db)
        .await?
        .ok_or_else(|| AppError::NotFound("league not found".to_string()))
}

/// Load a roster member of `league_id` (whose ownership the caller has proved). One in another
/// league is a **404**.
pub(crate) async fn load_member<C: ConnectionTrait>(
    db: &C,
    league_id: i32,
    player_id: i32,
) -> Result<league_player::Model, AppError> {
    LeaguePlayer::find_by_id(player_id)
        .filter(league_player::Column::LeagueId.eq(league_id))
        .one(db)
        .await?
        .ok_or_else(|| AppError::NotFound("player not found".to_string()))
}

/// Load a match of `league_id`. One in another league is a **404**.
pub(crate) async fn load_match<C: ConnectionTrait>(
    db: &C,
    league_id: i32,
    match_id: i32,
) -> Result<league_match::Model, AppError> {
    LeagueMatch::find_by_id(match_id)
        .filter(league_match::Column::LeagueId.eq(league_id))
        .one(db)
        .await?
        .ok_or_else(|| AppError::NotFound("match not found".to_string()))
}

/// Refuse a roster / round / match write to a finished league (`409`) — reopen it first.
pub(crate) fn require_open(league: &league::Model) -> Result<(), AppError> {
    if league.status == LEAGUE_ACTIVE {
        return Ok(());
    }
    Err(AppError::Conflict(
        "this league is finished; reopen it to change its roster or matches".to_string(),
    ))
}

/// The case-insensitive identity of a roster name (and of a seat name being matched to one).
pub(crate) fn name_key(name: &str) -> String {
    name.trim().to_lowercase()
}

/// Validate a pod size.
pub(crate) fn validate_pod_size(size: i32) -> Result<i32, AppError> {
    if (MIN_POD_SIZE..=MAX_POD_SIZE as i32).contains(&size) {
        return Ok(size);
    }
    Err(AppError::Validation(format!(
        "pod_size must be between {MIN_POD_SIZE} and {MAX_POD_SIZE}"
    )))
}

/// Validate a points value.
fn validate_points(points: i32, field: &str) -> Result<i32, AppError> {
    if (0..=MAX_POINTS).contains(&points) {
        return Ok(points);
    }
    Err(AppError::Validation(format!(
        "{field} must be between 0 and {MAX_POINTS}"
    )))
}

/// Validate a round number given on a request.
pub(crate) fn validate_round(round: i32) -> Result<i32, AppError> {
    if (1..=MAX_ROUNDS).contains(&round) {
        return Ok(round);
    }
    Err(AppError::Validation(format!(
        "round must be between 1 and {MAX_ROUNDS}"
    )))
}

/// Open a league write: begin a transaction and take the league row's **write lock as its
/// first statement** — the owner-scoped bump of `updated_at` (so an edit bubbles the league up)
/// — then read the league back through it. Every league write starts here and decides only
/// from what it reads through the returned transaction, so two writes to one league serialise
/// and the second sees the first's rows: no duplicate round, no table number drawn twice, no
/// member removed while a pairing seats them, no cap passed by two at once.
///
/// Write-first is what makes this hold on both backends: on Postgres the `UPDATE` takes the
/// row lock (a concurrent writer waits, then reads the committed rows — read committed); on
/// SQLite the deferred transaction takes the database write lock before it has read anything,
/// so it never holds a read snapshot it must later upgrade (`SQLITE_BUSY_SNAPSHOT`). An
/// unknown, foreign or other-game league updates nothing and is the usual **404**; the returned
/// model carries the stored `updated_at`, so a write's echo matches a following read.
pub(crate) async fn begin_league_write(
    db: &DatabaseConnection,
    user_id: i32,
    game: &str,
    league_id: i32,
    now: DateTimeUtc,
) -> Result<(DatabaseTransaction, league::Model), AppError> {
    use sea_orm::sea_query::Expr;
    let txn = db.begin().await?;
    let locked = League::update_many()
        .col_expr(league::Column::UpdatedAt, Expr::value(now))
        .filter(league::Column::Id.eq(league_id))
        .filter(league::Column::UserId.eq(user_id))
        .filter(league::Column::Game.eq(game))
        .exec(&txn)
        .await?;
    if locked.rows_affected == 0 {
        return Err(AppError::NotFound("league not found".to_string()));
    }
    let league = load_league(&txn, user_id, game, league_id).await?;
    Ok((txn, league))
}

/// Which league match a tracked game is, for the life detail's link back: one indexed lookup on
/// the match's unique `session_id`, scoped to the caller's leagues. `None` for a game in no
/// match.
pub(crate) async fn league_ref_for_session<C: ConnectionTrait>(
    db: &C,
    user_id: i32,
    session_id: i32,
) -> Result<Option<LifeLeagueRef>, AppError> {
    let found = LeagueMatch::find()
        .filter(league_match::Column::SessionId.eq(session_id))
        .find_also_related(League)
        .one(db)
        .await?;
    Ok(match found {
        Some((m, Some(league))) if league.user_id == user_id => Some(LifeLeagueRef {
            league_id: league.id,
            league_name: league.name,
            match_id: m.id,
            round: m.round,
            table_number: m.table_number,
        }),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validators_hold_their_bounds() {
        assert!(validate_pod_size(2).is_ok());
        assert!(validate_pod_size(12).is_ok());
        assert!(validate_pod_size(1).is_err());
        assert!(validate_pod_size(13).is_err());
        assert!(validate_points(0, "win_points").is_ok());
        assert!(validate_points(100, "win_points").is_ok());
        assert!(validate_points(-1, "win_points").is_err());
        assert!(validate_points(101, "win_points").is_err());
        assert!(validate_round(1).is_ok());
        assert!(validate_round(0).is_err());
        assert!(validate_round(MAX_ROUNDS + 1).is_err());
    }

    #[test]
    fn name_keys_fold_case_and_surrounding_space() {
        assert_eq!(name_key("  Alice "), "alice");
        assert_eq!(name_key("ALICE"), name_key("alice"));
    }

    #[test]
    fn a_patch_tells_null_from_absent() {
        let absent: UpdateLeaguePlayerRequest = serde_json::from_str("{}").unwrap();
        assert_eq!(absent.deck_id, Patch::Absent);
        let null: UpdateLeaguePlayerRequest = serde_json::from_str(r#"{"deck_id": null}"#).unwrap();
        assert_eq!(null.deck_id, Patch::Null);
        let set: UpdateLeaguePlayerRequest = serde_json::from_str(r#"{"deck_id": 7}"#).unwrap();
        assert_eq!(set.deck_id, Patch::Value(7));
        assert_eq!(set.deck_id.into_change(), Some(Some(7)));
    }
}
