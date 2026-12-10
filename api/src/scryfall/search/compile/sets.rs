//! Set filters: `set:` (set code) and `settype:` (the set's Scryfall set_type).

use sea_orm::Condition;
use sea_orm::Value;

use super::super::error::{SearchError, invalid, unsupported_op};
use super::super::lexer::Op;
use super::common::{cmp_sql, raw_vals};
use crate::db::Dialect;

pub(super) fn set(dialect: Dialect, op: Op, value: &str) -> Result<Condition, SearchError> {
    match op {
        Op::Colon | Op::Eq => Ok(raw_vals(
            dialect,
            "set_code = ?".to_string(),
            [value.to_lowercase()],
        )),
        Op::Ne => Ok(raw_vals(
            dialect,
            "set_code <> ?".to_string(),
            [value.to_lowercase()],
        )),
        _ => Err(unsupported_op("set", op)),
    }
}

/// Map a Scryfall `st:` value to the provider's stored `set_type`. Most pass
/// through unchanged; a couple of Scryfall aliases differ from the stored name.
fn normalize_set_type(v: &str) -> String {
    match v.to_lowercase().as_str() {
        "boxset" => "box",
        "unset" => "funny",
        other => other,
    }
    .to_string()
}

/// `st:` / `settype:` — match a printing whose *set* has the given Scryfall
/// `set_type` (e.g. `expansion`, `commander`, `funny`). `set_type` lives on
/// `card_sets`, not `cards`, so we resolve it with a game-scoped subquery on the
/// set code. `set_code` is non-null, so `IN` / `NOT IN` stay total (0/1) and the
/// leaf negates cleanly. An unrecognised set type simply matches no rows (mirrors
/// Scryfall, and lets new provider set types work without a code change).
pub(super) fn set_type(dialect: Dialect, op: Op, value: &str) -> Result<Condition, SearchError> {
    let st = normalize_set_type(value);
    let select = "SELECT code FROM card_sets WHERE game = ? AND LOWER(COALESCE(set_type, '')) = ?";
    let bind = || {
        [
            Value::from(crate::scryfall::GAME.to_string()),
            Value::from(st.clone()),
        ]
    };
    match op {
        Op::Colon | Op::Eq => Ok(raw_vals(dialect, format!("set_code IN ({select})"), bind())),
        Op::Ne => Ok(raw_vals(
            dialect,
            format!("set_code NOT IN ({select})"),
            bind(),
        )),
        _ => Err(unsupported_op("settype", op)),
    }
}

/// `prints <op> N` — number of printings of this card (its `oracle_id` siblings).
pub(super) fn prints_filter(
    dialect: Dialect,
    op: Op,
    value: &str,
) -> Result<Condition, SearchError> {
    let n: i64 = value
        .parse()
        .map_err(|_| invalid("prints", value, "expected a number"))?;
    Ok(sibling_count(dialect, "COUNT(*)", op, n))
}

/// `sets`/`papersets <op> N` — number of distinct sets this card appears in
/// (equal here since the catalogue is paper-only).
pub(super) fn sets_filter(dialect: Dialect, op: Op, value: &str) -> Result<Condition, SearchError> {
    let n: i64 = value
        .parse()
        .map_err(|_| invalid("sets", value, "expected a number"))?;
    Ok(sibling_count(dialect, "COUNT(DISTINCT c2.set_code)", op, n))
}

/// A `GAME`-scoped count of a card's `oracle_id` siblings, compared with `n` — **uncorrelated**:
/// one grouped pass over the game's oracle ids, then a hashed membership test per row.
///
/// Two rows have a fixed count the grouped pass can't see: a card with no `oracle_id` is its
/// own sole printing, in one set (count **1**), and a holdings row whose card is gone (the
/// listings' LEFT JOIN of `cards`, every `cards.*` NULL) counted **0** under the correlated
/// form — kept so a holdings `total` can't shift. Whether each satisfies `<op> n` is decided
/// here in Rust ([`holds`]), so the binds stay `[game, n]`:
///
/// ```sql
/// -- neither fixed count satisfies the comparison (prints>=20, sets>5, prints=0 is not one):
/// (cards.oracle_id IS NOT NULL AND cards.oracle_id IN (<grouped>))
/// -- one or both do (prints=1, prints<3, sets=1, prints!=1, …):
/// (CASE WHEN cards.id IS NULL THEN <0 op n> WHEN cards.oracle_id IS NULL THEN <1 op n>
///  ELSE cards.oracle_id IN (<grouped>) END)
/// -- <grouped> = SELECT c2.oracle_id FROM cards c2 WHERE c2.game = ? AND
/// --             c2.oracle_id IS NOT NULL GROUP BY c2.oracle_id HAVING <agg> <op> ?
/// ```
///
/// The correlated form this replaced (`(SELECT <agg> FROM cards c2 WHERE … c2.oracle_id =
/// cards.oracle_id …) <op> ?`) ran once per candidate row — 5.0M buffers for a bare
/// `prints>=20` on the real catalog, 75–95 s a request on prod; this one is a single pass of
/// `m..090`'s `(game, oracle_id, set_code)` index (which also keeps `sets`'
/// `COUNT(DISTINCT set_code)` covering — without it `-sets>5`'s first page regressed 649 →
/// 112k buffers). Semantics are unchanged: folded ★ rows count as printings (`c2` has no
/// `folded_onto_id` filter), and the leaf is total, so `-prints…` is exact: the inner
/// `c2.oracle_id IS NOT NULL` keeps a NULL out of the `IN` list (else `NOT IN` turns NULL and
/// negation silently drops rows), and the `IN` is only ever reached with a non-NULL
/// `oracle_id`.
///
/// **The fixed counts are `CASE` branches, never `OR` arms.** The first cut OR'd them in
/// (`… OR (cards.oracle_id IS NULL AND cards.id IS NOT NULL)`); Postgres pushes such a
/// `cards`-only disjunction below the holdings listings' `collection_items LEFT JOIN cards`, and
/// a ~200-card collection's `prints=1` / `sets=1` flipped from 200 primary-key probes to a Seq
/// Scan of all of `cards` (1.4k → 24k buffers, ~16 → ~80 ms warm, count and page alike); the
/// `CASE` keeps the nested loop. **And only when needed:** with no fixed-count branch to
/// render, the bare guarded `IN` stays — the `CASE` there was cheaper on most catalog pages
/// but tipped `sort=set` deep pages into walking the set index + heap (`prints>=20` 4.4k →
/// 97k buffers, `sets>5` 4.8k → 68.5k), which the bare form avoids.
///
/// **Holdings listings pay a floor.** The grouped `IN` is a whole-game aggregate whatever the
/// collection's size: a 5-card collection went 90 → ~670 buffers (`prints`) / ~1.5k (`sets`),
/// a 200-card one 14.6k → 1.4k–2.3k, a 20k-card one 930k → 24k (count; the old form there was
/// a per-row subplan over a hash join). The outer column stays `cards.`-qualified and the
/// inner alias `c2`, because the holdings listings apply this condition over an unaliased join
/// of `cards`. `agg` is a fixed aggregate; user input binds.
fn sibling_count(dialect: Dialect, agg: &str, op: Op, n: i64) -> Condition {
    let grouped = format!(
        "cards.oracle_id IN (SELECT c2.oracle_id FROM cards c2 WHERE c2.game = ? \
         AND c2.oracle_id IS NOT NULL GROUP BY c2.oracle_id HAVING {agg} {} ?)",
        cmp_sql(op)
    );
    let (orphan, lone) = (holds(0, op, n), holds(1, op, n));
    let sql = if orphan || lone {
        let literal = |b: bool| if b { "TRUE" } else { "FALSE" };
        format!(
            "(CASE WHEN cards.id IS NULL THEN {} WHEN cards.oracle_id IS NULL THEN {} \
             ELSE {grouped} END)",
            literal(orphan),
            literal(lone)
        )
    } else {
        // Neither fixed count matches, so both fixed-count rows are simply FALSE: the bare
        // guarded `IN` — the shape the catalog grid was measured on (see above).
        format!("(cards.oracle_id IS NOT NULL AND {grouped})")
    };
    raw_vals(
        dialect,
        sql,
        [
            Value::from(crate::scryfall::GAME.to_string()),
            Value::from(n),
        ],
    )
}

/// Whether a row whose count is the constant `count` satisfies `count <op> n`, mirroring
/// [`cmp_sql`]'s operator mapping — decided in Rust so the fixed-count branches need no bind.
fn holds(count: i64, op: Op, n: i64) -> bool {
    match op {
        Op::Colon | Op::Eq => count == n,
        Op::Ne => count != n,
        Op::Gt => count > n,
        Op::Ge => count >= n,
        Op::Lt => count < n,
        Op::Le => count <= n,
    }
}
