//! Tagger art-tag filter: `art:` / `arttag:` / `atag:` (issue #140) — matches cards
//! whose artwork carries a community Tagger tag, from the ingest-populated
//! `card_art_tags` table (see `crate::scryfall::art_tags`).

use sea_orm::Condition;
use sea_orm::Value;

use super::super::error::{SearchError, invalid, unsupported_op};
use super::super::lexer::Op;
use super::common::raw_vals;
use crate::db::Dialect;

/// Normalize user input to Tagger's slug shape: lowercase, whitespace runs collapsed to
/// single hyphens (`art:"Rashida Scalebane"` → `rashida-scalebane`). Anything else binds
/// as-is — an unknown slug just matches nothing. Shared with the MCP `find_cards_by_art` tool,
/// so a tag the assistant passes is spelled exactly the way the `art:` filter would read it.
pub(crate) fn normalize_slug(value: &str) -> String {
    value
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("-")
}

/// The probe behind every art-tag condition: a correlated, game-scoped lookup on the
/// mapping's `(game, tag_slug, illustration_id)` unique index. Binds the game and the slug,
/// in that order ([`probe_binds`]).
const ART_TAG_PROBE: &str = "SELECT 1 FROM card_art_tags WHERE card_art_tags.game = ? \
     AND card_art_tags.tag_slug = ? \
     AND card_art_tags.illustration_id = cards.illustration_id";

fn probe_binds(slug: &str) -> [Value; 2] {
    [
        Value::from(crate::scryfall::GAME.to_string()),
        Value::from(slug.to_string()),
    ]
}

/// The card's artwork carries the art tag `slug` — already normalised ([`normalize_slug`])
/// and non-empty. The **one** spelling of the art-tag `EXISTS` probe: the `art:` leaf below
/// compiles to it, and the MCP `find_cards_by_art` core
/// (`handlers::catalog::cards_by_art_tags`) ANDs one per tag, so the leaf and its index
/// stay in one seam. Total (0/1): a card without an `illustration_id` never matches.
pub(crate) fn art_tag_exists(dialect: Dialect, slug: &str) -> Condition {
    raw_vals(
        dialect,
        format!("EXISTS ({ART_TAG_PROBE})"),
        probe_binds(slug),
    )
}

/// `art:` / `arttag:` / `atag:` — the card's artwork carries the given art tag.
///
/// A correlated, game-scoped `EXISTS` probe ([`art_tag_exists`]) against the mapping's
/// `(game, tag_slug, illustration_id)` unique index. Hierarchy resolution happened at
/// ingest (a parent tag's rows already include every descendant's artworks), so no tree
/// walk here. A card without an `illustration_id` never matches (the NULL comparison is
/// false), so the leaf stays total (0/1) and `-`/`not:`/`!=` negate cleanly — matching
/// Scryfall, where `-art:x` includes cards with untagged or absent artwork. An
/// unrecognised tag simply matches no rows (also Scryfall's behaviour).
pub(super) fn art_tag(dialect: Dialect, op: Op, value: &str) -> Result<Condition, SearchError> {
    let slug = normalize_slug(value);
    if slug.is_empty() {
        return Err(invalid("art", value, "expected a tag name"));
    }
    match op {
        Op::Colon | Op::Eq => Ok(art_tag_exists(dialect, &slug)),
        Op::Ne => Ok(raw_vals(
            dialect,
            format!("NOT EXISTS ({ART_TAG_PROBE})"),
            probe_binds(&slug),
        )),
        _ => Err(unsupported_op("art", op)),
    }
}
