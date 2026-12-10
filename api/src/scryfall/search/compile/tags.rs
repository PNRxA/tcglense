//! Tagger tag filters — `art:` / `arttag:` / `atag:` (art tags, issue #140) and `otag:` /
//! `oracletag:` / `function:` (oracle tags, issue #760). Each matches cards carrying a
//! community Tagger tag, from its kind's ingest-populated mapping table (`card_art_tags` /
//! `card_oracle_tags`, see `crate::scryfall::tags`). One leaf, parameterised by the
//! [`TagKind`]: the two differ only in the table probed and the `cards` column joined.

use sea_orm::Condition;
use sea_orm::Value;

use super::super::error::{SearchError, invalid, unsupported_op};
use super::super::lexer::Op;
use super::common::raw_vals;
use crate::db::Dialect;
use crate::scryfall::tags::{ArtTags, OracleTags, TagKind};

/// Normalize user input to Tagger's slug shape: lowercase, whitespace runs collapsed to
/// single hyphens (`art:"Rashida Scalebane"` → `rashida-scalebane`, `otag:"spot removal"`
/// → `spot-removal`). Anything else binds as-is — an unknown slug just matches nothing.
fn normalize_slug(value: &str) -> String {
    value
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("-")
}

/// `art:` / `arttag:` / `atag:` — the card's artwork carries the given art tag.
pub(super) fn art_tag(dialect: Dialect, op: Op, value: &str) -> Result<Condition, SearchError> {
    tag_leaf::<ArtTags>(dialect, "art", op, value)
}

/// `otag:` / `oracletag:` / `function:` — the card (any printing: tags key on the gameplay
/// identity) carries the given oracle tag.
pub(super) fn oracle_tag(dialect: Dialect, op: Op, value: &str) -> Result<Condition, SearchError> {
    tag_leaf::<OracleTags>(dialect, "otag", op, value)
}

/// The shared leaf: the card's `K` join id carries the given tag.
///
/// A correlated, game-scoped `EXISTS` probe against the mapping's `(game, tag_slug,
/// <join id>)` unique index; the `cards` side of the semi-join rides `(game, <join id>)`
/// (`m..068` for artworks, `m..009` for oracle ids). Hierarchy resolution happened at
/// ingest (a parent tag's rows already include every descendant's targets), so no tree
/// walk here. A card without the join id never matches (the NULL comparison is false), so
/// the leaf stays total (0/1) and `-`/`not:`/`!=` negate cleanly — matching Scryfall, where
/// `-art:x` includes cards with untagged or absent artwork. An unrecognised tag simply
/// matches no rows (also Scryfall's behaviour). `key` names the filter in errors.
fn tag_leaf<K: TagKind>(
    dialect: Dialect,
    key: &str,
    op: Op,
    value: &str,
) -> Result<Condition, SearchError> {
    let slug = normalize_slug(value);
    if slug.is_empty() {
        return Err(invalid(key, value, "expected a tag name"));
    }
    // Only fixed table/column constants from the kind are interpolated; both values bind.
    let (table, column) = (K::MAPPING_TABLE, K::JOIN_COLUMN);
    let select = format!(
        "SELECT 1 FROM {table} WHERE {table}.game = ? \
         AND {table}.tag_slug = ? \
         AND {table}.{column} = cards.{column}"
    );
    let bind = || {
        [
            Value::from(crate::scryfall::GAME.to_string()),
            Value::from(slug.clone()),
        ]
    };
    match op {
        Op::Colon | Op::Eq => Ok(raw_vals(dialect, format!("EXISTS ({select})"), bind())),
        Op::Ne => Ok(raw_vals(dialect, format!("NOT EXISTS ({select})"), bind())),
        _ => Err(unsupported_op(key, op)),
    }
}
