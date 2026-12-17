//! The event aggregate (`chains.rs`) against a migrated database: its plan rides the covering
//! index, and both backends' groupings answer exactly what a brute-force fold of every event
//! does. The fixture and the brute force are `pub(crate)` so `integration_pg.rs` runs the same
//! pin on Postgres.

use std::collections::BTreeMap;

use chrono::Utc;
use sea_orm::{ActiveModelTrait, ConnectionTrait, DatabaseConnection, EntityTrait, Set};

use crate::db::Dialect;
use crate::entities::prelude::{LifeEvent, LifeSession};
use crate::entities::{life_event, life_session, life_session_player};

use super::super::counters::{
    COUNTER_COMMANDER_DAMAGE, COUNTER_ENERGY, COUNTER_LIFE, COUNTER_POISON,
};
use super::super::{
    KIND_ADJUST, RESULT_LOSS, RESULT_NONE, RESULT_WIN, STATUS_ACTIVE, STATUS_FINISHED,
};
use super::chains::chain_totals;
use super::finished_session_ids;

/// One chain as compared: `(player_id, source_player_id, counter, total)`.
pub(crate) type Chain = (i32, Option<i32>, String, i64);

/// The fixture's game.
pub(crate) const GAME: &str = "mtg";

async fn session(db: &DatabaseConnection, user_id: i32, game: &str, status: &str) -> i32 {
    let now = Utc::now();
    life_session::ActiveModel {
        user_id: Set(user_id),
        game: Set(game.to_string()),
        name: Set(None),
        format: Set(Some("commander".to_string())),
        starting_life: Set(40),
        layout: Set("auto".to_string()),
        counters: Set(format!("{COUNTER_COMMANDER_DAMAGE},{COUNTER_POISON}")),
        status: Set(status.to_string()),
        started_at: Set(now),
        finished_at: Set((status == STATUS_FINISHED).then_some(now)),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(db)
    .await
    .expect("insert session")
    .id
}

async fn seat(db: &DatabaseConnection, session_id: i32, position: i32, result: &str) -> i32 {
    let now = Utc::now();
    life_session_player::ActiveModel {
        session_id: Set(session_id),
        position: Set(position),
        name: Set(format!("Seat {position}")),
        deck_id: Set(None),
        commander_card_id: Set(None),
        starting_life: Set(40),
        life: Set(40),
        rotation: Set(0),
        result: Set(result.to_string()),
        league_player_id: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(db)
    .await
    .expect("insert seat")
    .id
}

async fn event(
    db: &DatabaseConnection,
    session_id: i32,
    player_id: i32,
    counter: &str,
    source_player_id: Option<i32>,
    delta: i32,
) {
    life_event::ActiveModel {
        session_id: Set(session_id),
        player_id: Set(player_id),
        delta: Set(delta),
        // Not read by the aggregate; any value does.
        life_after: Set(0),
        kind: Set(KIND_ADJUST.to_string()),
        counter: Set(counter.to_string()),
        source_player_id: Set(source_player_id),
        created_at: Set(Utc::now()),
        ..Default::default()
    }
    .insert(db)
    .await
    .expect("insert event");
}

/// One table of four with a spread of every counter: commander damage from two sources (one
/// chain hit repeatedly, one healed back to zero), poison, and life/energy the aggregate skips.
async fn table(db: &DatabaseConnection, session_id: i32, salt: i32) {
    let a = seat(db, session_id, 0, RESULT_WIN).await;
    let b = seat(db, session_id, 1, RESULT_LOSS).await;
    let c = seat(db, session_id, 2, RESULT_LOSS).await;
    let d = seat(db, session_id, 3, RESULT_NONE).await;
    for hit in [7, 5 + salt, 9] {
        event(db, session_id, b, COUNTER_COMMANDER_DAMAGE, Some(a), hit).await;
    }
    event(db, session_id, b, COUNTER_COMMANDER_DAMAGE, Some(c), 4).await;
    event(db, session_id, c, COUNTER_COMMANDER_DAMAGE, Some(a), 21).await;
    // A mis-tap corrected: the chain sums to zero but still exists.
    event(db, session_id, a, COUNTER_COMMANDER_DAMAGE, Some(d), 3).await;
    event(db, session_id, a, COUNTER_COMMANDER_DAMAGE, Some(d), -3).await;
    for step in [1, 2, 3 + salt, 4] {
        event(db, session_id, c, COUNTER_POISON, None, step).await;
    }
    event(db, session_id, d, COUNTER_POISON, None, 10).await;
    event(db, session_id, d, COUNTER_POISON, None, -2).await;
    event(db, session_id, b, COUNTER_LIFE, None, -21).await;
    event(db, session_id, a, COUNTER_LIFE, None, 5).await;
    event(db, session_id, a, COUNTER_ENERGY, None, 2).await;
}

/// Seed a caller with three finished games, one active game and one finished game of another
/// game slug, plus a second user's finished game — only the caller's three finished `GAME`
/// tables count. Returns the caller's id.
pub(crate) async fn seed(db: &DatabaseConnection) -> i32 {
    let me = crate::test_support::insert_user(db, "chains-me@example.com").await;
    let other = crate::test_support::insert_user(db, "chains-other@example.com").await;
    for salt in 0..3 {
        let id = session(db, me, GAME, STATUS_FINISHED).await;
        table(db, id, salt).await;
    }
    let active = session(db, me, GAME, STATUS_ACTIVE).await;
    table(db, active, 10).await;
    let other_game = session(db, me, "other", STATUS_FINISHED).await;
    table(db, other_game, 20).await;
    let foreign = session(db, other, GAME, STATUS_FINISHED).await;
    table(db, foreign, 30).await;
    me
}

/// Every chain the stats should see, folded in Rust from every event row.
pub(crate) async fn brute_force(db: &DatabaseConnection, user_id: i32) -> Vec<Chain> {
    let finished: Vec<i32> = LifeSession::find()
        .all(db)
        .await
        .expect("sessions")
        .into_iter()
        .filter(|s| s.user_id == user_id && s.game == GAME && s.status == STATUS_FINISHED)
        .map(|s| s.id)
        .collect();
    let mut chains: BTreeMap<(i32, Option<i32>, String), i64> = BTreeMap::new();
    for e in LifeEvent::find().all(db).await.expect("events") {
        let counted = e.counter == COUNTER_COMMANDER_DAMAGE || e.counter == COUNTER_POISON;
        if counted && finished.contains(&e.session_id) {
            *chains
                .entry((e.player_id, e.source_player_id, e.counter))
                .or_default() += i64::from(e.delta);
        }
    }
    chains
        .into_iter()
        .map(|((p, s, c), t)| (p, s, c, t))
        .collect()
}

/// The aggregate's answer with `dialect`'s grouping (either runs on either backend).
pub(crate) async fn aggregate<C: ConnectionTrait>(
    db: &C,
    dialect: Dialect,
    user_id: i32,
) -> Vec<Chain> {
    chain_totals(db, dialect, finished_session_ids(user_id, GAME))
        .await
        .expect("chain totals")
        .into_iter()
        .map(|c| (c.player_id, c.source_player_id, c.counter, c.total))
        .collect()
}

/// The aggregate statement (`dialect`'s grouping) as `(sql, values)`, for an `EXPLAIN`.
pub(crate) fn statement(
    dialect: Dialect,
    backend: sea_orm::DatabaseBackend,
    user_id: i32,
) -> sea_orm::Statement {
    use sea_orm::QueryTrait;
    super::chains::chain_totals_query(dialect, finished_session_ids(user_id, GAME)).build(backend)
}

#[tokio::test]
async fn both_groupings_answer_the_brute_force_fold() {
    let db = crate::test_support::migrated_memory_db().await;
    let me = seed(&db).await;
    let expected = brute_force(&db, me).await;
    // Three tables × (four commander-damage chains + two poison chains).
    assert_eq!(expected.len(), 18, "{expected:?}");
    assert!(
        expected.iter().any(|c| c.3 == 0),
        "a chain healed to zero is still a chain"
    );
    assert_eq!(aggregate(&db, Dialect::Sqlite, me).await, expected);
    assert_eq!(aggregate(&db, Dialect::Postgres, me).await, expected);
}

#[tokio::test]
async fn the_sqlite_aggregate_is_index_only_and_sorts_nothing() {
    let db = crate::test_support::migrated_memory_db().await;
    let me = seed(&db).await;
    let built = statement(Dialect::Sqlite, db.get_database_backend(), me);
    let explain = sea_orm::Statement::from_sql_and_values(
        db.get_database_backend(),
        format!("EXPLAIN QUERY PLAN {}", built.sql),
        built.values.map(|v| v.0).unwrap_or_default(),
    );
    let lines: Vec<String> = db
        .query_all(explain)
        .await
        .expect("explain")
        .iter()
        .map(|row| row.try_get::<String>("", "detail").expect("detail"))
        .collect();
    assert!(
        lines.iter().any(|l| l.contains("life_events")
            && l.contains("USING COVERING INDEX idx_life_events_session_counter_chain")),
        "the events must be read index-only: {lines:?}"
    );
    assert!(
        !lines.iter().any(|l| l.contains("TEMP B-TREE")),
        "the GROUP BY must follow the index order: {lines:?}"
    );
}
