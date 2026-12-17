//! The artist leaf. `a:`/`artist:` is the free-text substring (or `/regex/`) every text column
//! has; `a=`/`artist=` is **one whole credited artist** — the leaf the artist leaderboard's,
//! the set stats' and the card page's artist links open, so "Ann Lee" never lists "Joann Lee".
//!
//! A credit is the printing's `artist` string; its **parts** are what ` & ` (co-artists) and
//! ` // ` (faces) separate. `a=X` matches iff X — whitespace collapsed, case-folded, its own
//! ` // ` read as ` & ` — is a whole run of consecutive parts: the whole credit, or one or more
//! whole parts of it (`a="Ann Lee"` finds `"Ann Lee"`, `"Ann Lee & Bo"`, `"Bo // Ann Lee"`,
//! never `"Joann Lee"`). That covers every name either stats fold produces —
//! `handlers::catalog::artist_stats::aggregate::split_credit` (split on both separators) and
//! `handlers::catalog::set_stats::fold::artist_credits` (a joint credit kept whole, or split
//! on ` & `) both name a run — so a stats row's link always finds the printings it counts.
//!
//! **It reads the credit string alone, never `artist_ids`.** The stats keep a ` & ` credit
//! whole when the printing records exactly one artist id (`"Greg & Tim Hildebrandt"`); a string
//! leaf can't see that count, so it treats that ` & ` as a separator like any other: the duo's
//! own link still finds it (a run of two parts), and so would a link for one of its halves
//! (`a="Tim Hildebrandt"`) — the one way a leaderboard link can list a printing its row does
//! not count. (The set stats' own split is stricter still — it keeps a credit whole unless it
//! has one id per name, and never cuts ` // ` — so a set row's link can also list a printing
//! that row keeps under a joint name; the row's own printings are always found.) Reading
//! `artist_ids` would close that gap and take every `a=` listing off the index-only path: on
//! Postgres `artist` is in `m..089`'s `idx_cards_listing` `INCLUDE` list (which is full, at
//! Postgres' 32-column cap) and `artist_ids` is not. Measured on Postgres 16 over 110k
//! synthetic printings with a realistic 27.5k-page heap: `a=` counts with a parallel
//! index-only scan of the listing index (1.3k buffers, the same as `a:`) and its default-order
//! page walks it index-only (60 buffers); the same leaf reading `artist_ids` too is a 27.5k-
//! buffer seq scan. The rendered SQL is pinned to read `artist` only
//! (`artist_exact_reads_only_the_artist_column`).
//!
//! One `LIKE` over a delimiter-wrapped expression of `artist` — the `array_member_expr`
//! idiom with ` & ` as the delimiter — no subquery, no join, total (a NULL credit is `''`, so
//! `-a=` negates cleanly, over the holdings listings' LEFT JOIN too). There is no expression
//! index to stay in step with: on Postgres the listing index carries `artist` itself, so any
//! expression over it is answered index-only; SQLite has no artist index (a scan, as `a:`).

use sea_orm::Condition;
use sea_orm::sea_query::SimpleExpr;

use super::super::error::{SearchError, invalid, unsupported_op};
use super::super::lexer::Op;
use super::common::{cond_one, cust_vals, escape_like};
use super::text::{as_regex, text_pattern};
use crate::db::Dialect;

/// Between two co-credited artists — `split_credit`'s `CO_ARTIST_SEPARATOR`.
const CO_ARTIST: &str = " & ";
/// Between two faces' credits — `split_credit`'s `FACE_SEPARATOR`.
const FACE: &str = " // ";

/// `a:` / `a=` (and the `artist` spelling). A `/regex/` is a regex under either operator.
pub(super) fn artist(dialect: Dialect, op: Op, value: &str) -> Result<Condition, SearchError> {
    match op {
        Op::Colon => Ok(cond_one(text_pattern(dialect, "artist", value)?)),
        Op::Eq if as_regex(value).is_some() => {
            Ok(cond_one(text_pattern(dialect, "artist", value)?))
        }
        Op::Eq => credited_artist(dialect, value).map(cond_one),
        _ => Err(unsupported_op("artist", op)),
    }
}

/// The credit with every separator spelled ` & ` and wrapped in ` & ` at both ends, so a whole
/// run of parts is exactly a ` & `-delimited substring: `' & ' || REPLACE(LOWER(COALESCE(artist,
/// '')), ' // ', ' & ') || ' & '`. The literals are inline (never bound), like every other
/// fixed fragment the compiler interpolates.
fn delimited_credit_expr() -> String {
    format!(
        "('{CO_ARTIST}' || REPLACE(LOWER(COALESCE(artist, '')), '{FACE}', '{CO_ARTIST}') || \
         '{CO_ARTIST}')"
    )
}

/// The typed name in the expression's terms: whitespace collapsed, ` // ` read as ` & `, then
/// case-folded the way the backend's `LOWER()` folds — ASCII on SQLite (its `LOWER()`), full
/// Unicode on Postgres (whose `LOWER()` folds `É` too). `None` when nothing is left.
fn credit_needle(dialect: Dialect, value: &str) -> Option<String> {
    let collapsed = value.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        return None;
    }
    let joined = collapsed.replace(FACE, CO_ARTIST);
    Some(match dialect {
        Dialect::Sqlite => joined.to_ascii_lowercase(),
        Dialect::Postgres => joined.to_lowercase(),
    })
}

fn credited_artist(dialect: Dialect, value: &str) -> Result<SimpleExpr, SearchError> {
    let needle = credit_needle(dialect, value)
        .ok_or_else(|| invalid("artist", value, "an artist name is required"))?;
    let pattern = format!("%{CO_ARTIST}{}{CO_ARTIST}%", escape_like(&needle));
    Ok(cust_vals(
        dialect,
        format!("{} LIKE ? ESCAPE '\\'", delimited_credit_expr()),
        [pattern],
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_needle_collapses_whitespace_and_reads_a_face_separator_as_a_co_credit() {
        let n = |v| credit_needle(Dialect::Sqlite, v);
        assert_eq!(n("  Ann   LEE "), Some("ann lee".into()));
        assert_eq!(n("Ann Lee // Bo"), Some("ann lee & bo".into()));
        assert_eq!(
            n("Greg & Tim Hildebrandt"),
            Some("greg & tim hildebrandt".into())
        );
        assert_eq!(n("   "), None);
        // SQLite's LOWER() is ASCII-only; Postgres' folds the accent's capital too.
        assert_eq!(n("Émile"), Some("Émile".into()));
        assert_eq!(
            credit_needle(Dialect::Postgres, "Émile"),
            Some("émile".into())
        );
    }
}
