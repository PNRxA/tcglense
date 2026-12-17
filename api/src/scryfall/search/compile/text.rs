//! Free-text filters: name / type / oracle substring and exact matches.

use sea_orm::Condition;
use sea_orm::sea_query::SimpleExpr;

use super::super::error::{SearchError, invalid, unsupported_op};
use super::super::lexer::Op;
use super::common::{cond_one, cust_vals, escape_like};
use crate::db::Dialect;

/// The card text columns `m..027` builds a `pg_trgm` GIN index on, over
/// [`indexed_text_expr`] — the migration iterates this list, so a column is indexed iff it
/// is here, and [`regex_expr`] renders the indexed subject for exactly these.
pub(crate) const TRGM_INDEXED_TEXT_COLUMNS: [&str; 3] = ["name", "type_line", "oracle_text"];

/// `LOWER(COALESCE(col, ''))` — the **one** spelling of a case-folded text column that
/// `m..027`'s trigram indexes are built on (the migration renders its `CREATE INDEX` through
/// this function). Postgres uses an expression index only while the query renders the
/// identical expression, so every leaf that should ride those indexes — [`contains`],
/// [`exact`], the Postgres [`regex_expr`], `handlers::catalog::indexed_name_like` — renders
/// through here rather than a second copy of the string. The `''` is inline, never bound (the
/// planner matches the index expression textually). Changing this text needs a **new
/// migration that drops and recreates** `idx_cards_{name,type_line,oracle_text}_trgm` (a
/// deployed Postgres keeps the index it built; `CREATE INDEX IF NOT EXISTS` matches on the
/// name) — `text_leaves_render_the_trgm_indexed_expression` pins the literal for that reason.
pub(crate) fn indexed_text_expr(col: &str) -> String {
    format!("LOWER(COALESCE({col}, ''))")
}

/// Case-insensitive substring match; total (NULL → no match). Folds both sides to
/// lower-case (`LOWER(col) LIKE lowered-pattern`) so the match is case-insensitive
/// on Postgres too; `to_ascii_lowercase` matches SQLite's ASCII-only `LOWER()`/LIKE
/// fold exactly, so the SQLite result set is byte-identical to the pre-Postgres form.
pub(super) fn contains(dialect: Dialect, col: &str, value: &str) -> SimpleExpr {
    let pattern = format!("%{}%", escape_like(value).to_ascii_lowercase());
    cust_vals(
        dialect,
        format!("{} LIKE ? ESCAPE '\\'", indexed_text_expr(col)),
        [pattern],
    )
}

/// Case-insensitive exact match (wildcard-free LIKE), LOWER-both like [`contains`].
pub(super) fn exact(dialect: Dialect, col: &str, value: &str) -> SimpleExpr {
    let pattern = escape_like(value).to_ascii_lowercase();
    cust_vals(
        dialect,
        format!("{} LIKE ? ESCAPE '\\'", indexed_text_expr(col)),
        [pattern],
    )
}

pub(super) fn text_field(
    dialect: Dialect,
    col: &str,
    key: &str,
    op: Op,
    value: &str,
) -> Result<Condition, SearchError> {
    match op {
        Op::Colon | Op::Eq => Ok(cond_one(text_pattern(dialect, col, value)?)),
        _ => Err(unsupported_op(key, op)),
    }
}

/// A text-column predicate: a Scryfall `/regex/` literal compiles to a regex match,
/// otherwise a case-insensitive substring.
pub(super) fn text_pattern(
    dialect: Dialect,
    col: &str,
    value: &str,
) -> Result<SimpleExpr, SearchError> {
    match as_regex(value) {
        Some(pattern) => regex_expr(dialect, col, pattern),
        None => Ok(contains(dialect, col, value)),
    }
}

/// Recognise a `/pattern/` regex literal, returning the inner pattern.
pub(super) fn as_regex(value: &str) -> Option<&str> {
    let bytes = value.as_bytes();
    if bytes.len() >= 2 && bytes[0] == b'/' && bytes[bytes.len() - 1] == b'/' {
        Some(&value[1..value.len() - 1])
    } else {
        None
    }
}

/// Compile a regex literal to a case-insensitive regex match. On SQLite this is
/// `COALESCE(col, '') REGEXP (?i)pattern` (the registered Rust-`regex` UDF). On Postgres it
/// is a POSIX ARE `~*` (already CI) whose subject, for a trigram-indexed column
/// ([`TRGM_INDEXED_TEXT_COLUMNS`]), is the index's own [`indexed_text_expr`] —
/// `LOWER(COALESCE(col, '')) ~* pattern` — so `pg_trgm` can extract the pattern's trigrams
/// and answer it from `m..027`'s GIN index instead of a scan of the wide `cards` heap
/// (`o:/whenever .* dies/` 23.9k → 2.1k buffers on the real catalog; a pattern with no
/// extractable trigram, `o:/x/`, keeps the seq scan with identical buffers and pays a little
/// CPU for the per-row `LOWER`). Other columns (`ft:`, `a:`, `wm:`) keep
/// `COALESCE(col, '') ~*`: no index to reach.
///
/// Lowering the subject is a no-op under `~*` for every character with a 1:1 case mapping —
/// `~*` already matches every case variant of each pattern character (back-references, POSIX
/// classes, `[A-Z]` and anchors agree; 58/58 patterns × {plain, NOT} identical on the real
/// catalog). It diverges only for characters whose lower-casing is not 1:1 — `İ` (U+0130),
/// the titlecase digraphs `ǅ ǈ ǋ ǲ`, Greek final sigma — none of which occur in any card's
/// name, type line or rules text (every non-ASCII character there is checked to map 1:1).
///
/// The pattern is validated with the `regex` crate (a bad pattern is a 422) — a best-effort
/// gate under Postgres, whose POSIX ARE syntax differs from Rust-regex for exotic constructs
/// (`\d`, `\b`, lookaround, lazy quantifiers).
fn regex_expr(dialect: Dialect, col: &str, pattern: &str) -> Result<SimpleExpr, SearchError> {
    let ci = format!("(?i){pattern}");
    regex::Regex::new(&ci).map_err(|_| invalid("regex", pattern, "invalid regular expression"))?;
    let subject = match dialect {
        Dialect::Postgres if TRGM_INDEXED_TEXT_COLUMNS.contains(&col) => indexed_text_expr(col),
        _ => format!("COALESCE({col}, '')"),
    };
    Ok(cust_vals(
        dialect,
        format!("{subject} {} ?", dialect.regex_operator()),
        [dialect.regex_pattern(pattern)],
    ))
}
