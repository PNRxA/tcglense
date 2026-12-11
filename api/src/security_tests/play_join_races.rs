//! The seat joins' unique-index backstops, made to fire on SQLite (the scenarios, and why the
//! races need staging at all, are `handlers::tools::play::join_races`; `integration_pg` runs
//! the same scenarios on live Postgres, plus a genuinely concurrent join).

use super::harness::test_state;
use crate::handlers::tools::play::join_races;

#[tokio::test]
async fn the_assistant_index_collision_hands_back_the_winners_seat() {
    join_races::assistant_index_collision(&test_state().await, "SQ").await;
}

#[tokio::test]
async fn a_chair_lost_once_is_retried_at_the_next_free_chair() {
    join_races::seat_index_collision_then_retry(&test_state().await, "SQ").await;
}

#[tokio::test]
async fn a_chair_lost_on_every_attempt_is_a_conflict_and_seats_nothing() {
    join_races::seat_index_collision_exhausted(&test_state().await, "SQ").await;
}

#[tokio::test]
async fn the_human_joins_chair_collision_is_a_conflict() {
    join_races::human_join_collision(&test_state().await, "SQ").await;
}
