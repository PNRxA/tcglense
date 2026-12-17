//! The event aggregate behind the play stats: `SUM(delta)` per `(seat, counter, source)` chain
//! for commander damage and poison, over the caller's finished sessions — one grouped statement,
//! never an event row in memory.
//!
//! It rides `idx_life_events_session_counter_chain` (`session_id, counter, player_id,
//! source_player_id, delta`, migration `m…100`): the session subquery and the two counters seek
//! into it and every selected column is in it, so the read is index-only. Only the `GROUP BY`
//! differs per backend, each the one its planner aggregates best:
//!
//! - **SQLite** groups in the index's own order (`session_id, counter, player_id,
//!   source_player_id`), so it aggregates while it walks — no `TEMP B-TREE FOR GROUP BY` (pinned
//!   by `chain_tests`).
//! - **Postgres** groups by the chain (`player_id, source_player_id, counter`) and hash-aggregates
//!   over a nested-loop index-only scan; handed the index order it switches to a merge-join
//!   group aggregate over the whole index, which measured slower.
//!
//! The two groupings are the same partition: an event's `session_id` is always its seat's
//! session (the one writer, `events::adjust_life_for` — REST and MCP alike — inserts only for a seat `load_seat_on` found in
//! that session; `undo_life_event_for`'s re-fold rewrites `delta`/`life_after` only; a seat's `session_id` is
//! set once at insert and never updated), so `player_id` decides `session_id`. [`merge`] folds
//! any same-chain rows together anyway, so the fold's input is one row per chain whichever
//! grouping ran — the answer cannot depend on the backend.

use std::collections::BTreeMap;

use sea_orm::{
    ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter, QuerySelect, Select,
    sea_query::SelectStatement,
};

use crate::db::Dialect;
use crate::entities::life_event;
use crate::entities::prelude::LifeEvent;
use crate::error::AppError;

use super::super::counters::{COUNTER_COMMANDER_DAMAGE, COUNTER_POISON};
use super::fold::ChainTotal;

/// One aggregated row as selected: `(player_id, source_player_id, counter, SUM(delta))`.
type ChainTuple = (i32, Option<i32>, String, Option<i64>);

/// The grouped statement, scoped to the session ids `finished_ids` selects.
pub(super) fn chain_totals_query(
    dialect: Dialect,
    finished_ids: SelectStatement,
) -> Select<life_event::Entity> {
    let select = LifeEvent::find()
        .select_only()
        .column(life_event::Column::PlayerId)
        .column(life_event::Column::SourcePlayerId)
        .column(life_event::Column::Counter)
        .column_as(life_event::Column::Delta.sum(), "total")
        .filter(life_event::Column::SessionId.in_subquery(finished_ids))
        .filter(life_event::Column::Counter.is_in([COUNTER_COMMANDER_DAMAGE, COUNTER_POISON]));
    match dialect {
        Dialect::Sqlite => select
            .group_by(life_event::Column::SessionId)
            .group_by(life_event::Column::Counter)
            .group_by(life_event::Column::PlayerId)
            .group_by(life_event::Column::SourcePlayerId),
        Dialect::Postgres => select
            .group_by(life_event::Column::PlayerId)
            .group_by(life_event::Column::SourcePlayerId)
            .group_by(life_event::Column::Counter),
    }
}

/// Run [`chain_totals_query`] and [`merge`] its rows into one total per chain.
pub(super) async fn chain_totals<C: ConnectionTrait>(
    db: &C,
    dialect: Dialect,
    finished_ids: SelectStatement,
) -> Result<Vec<ChainTotal>, AppError> {
    let rows: Vec<ChainTuple> = chain_totals_query(dialect, finished_ids)
        .into_tuple()
        .all(db)
        .await?;
    Ok(merge(rows))
}

/// One [`ChainTotal`] per `(player_id, source_player_id, counter)`, summing any rows that share
/// it (none do — see the module docs — but the fold's input then never depends on the grouping).
/// Ordered by that key, so the output is deterministic too.
fn merge(rows: Vec<ChainTuple>) -> Vec<ChainTotal> {
    let mut chains: BTreeMap<(i32, Option<i32>, String), i64> = BTreeMap::new();
    for (player_id, source_player_id, counter, total) in rows {
        *chains
            .entry((player_id, source_player_id, counter))
            .or_default() += total.unwrap_or(0);
    }
    chains
        .into_iter()
        .map(
            |((player_id, source_player_id, counter), total)| ChainTotal {
                player_id,
                source_player_id,
                counter,
                total,
            },
        )
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_sums_rows_that_share_a_chain() {
        let merged = merge(vec![
            (1, Some(2), "commander_damage".into(), Some(3)),
            (1, None, "poison".into(), None),
            (1, Some(2), "commander_damage".into(), Some(4)),
            (1, Some(3), "commander_damage".into(), Some(5)),
        ]);
        let got: Vec<(i32, Option<i32>, &str, i64)> = merged
            .iter()
            .map(|c| (c.player_id, c.source_player_id, c.counter.as_str(), c.total))
            .collect();
        assert_eq!(
            got,
            vec![
                (1, None, "poison", 0),
                (1, Some(2), "commander_damage", 7),
                (1, Some(3), "commander_damage", 5),
            ]
        );
    }
}
