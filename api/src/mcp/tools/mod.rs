//! The MCP tools, one file per family. Each exposes its input type (deserialised from the
//! call's `arguments`, with a JSON Schema derived from it), its [`rmcp::model::Tool`]
//! definition and a `run` function over the in-process cores the REST handlers use.
//!
//! A tool returns `Result<impl Serialize, ToolFailure>`: the `Ok` value becomes the
//! result's `structuredContent` (plus a text block with the same JSON); a [`ToolFailure`]
//! becomes a result with `isError: true` and the message, which the assistant can read and
//! act on. JSON-RPC errors are reserved for a call the server cannot route or whose
//! arguments do not deserialise (`-32602`, in `server.rs`).

pub mod account;
pub mod adjust;
pub mod alerts;
pub mod art_tags;
pub mod buildable_precons;
pub mod buy_list;
pub mod card_detail;
pub mod card_printings;
pub mod catalog_info;
pub mod deck_analysis;
pub mod deck_cards;
pub mod deck_compare;
pub mod deck_containing;
pub mod deck_copy;
pub mod deck_folders;
pub mod deck_move;
pub mod deck_needed;
pub mod deck_printings;
pub mod deck_section_write;
pub mod deck_sections;
pub mod deck_shared;
pub mod deck_snapshots;
pub mod deck_to_collection;
pub mod deck_write;
pub mod decks;
pub mod holdings;
pub mod holdings_analysis;
pub mod holdings_list;
pub mod keywords;
pub mod life;
pub mod oracle_tags;
pub mod play;
pub mod precons;
pub mod preview;
pub mod printings;
pub mod product_adjust;
pub mod product_analysis;
pub mod product_holdings;
pub mod products;
pub mod public_handle;
pub mod public_profile;
pub mod rate;
pub mod releases;
pub mod rules;
pub mod search;
pub mod sets;
pub mod sharing;
pub mod tag_lookup;
pub mod transfer;

use std::collections::HashMap;
use std::sync::Arc;

use rmcp::model::{JsonObject, ToolAnnotations};
use rmcp::schemars::JsonSchema;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};

use crate::catalog;
use crate::entities::{card, prelude::Card};
use crate::error::AppError;
use crate::handlers::shared::require_game;
use crate::state::AppState;

use super::auth::McpPrincipal;
use super::dto::Links;
use super::seal::DeckSeal;

/// The game a tool works on when the call names none.
pub const DEFAULT_GAME: &str = "mtg";

/// Longest input in the card-search grammar, in characters (after trimming): `search_cards`'
/// `filter`, `list_holdings`' `query`, `export_holdings`' / `get_buy_list`'s `filter` and
/// `get_product`'s card `query` — every tool input the listing's compiler parses. Room for
/// `set:<code> unique:prints (cn:1 or cn:2 or …)` with ~90 collector numbers; the parser's
/// own bounds (4096 bytes — which 1000 four-byte characters stay under — 256 tokens, depth 64,
/// the REST `q`'s only limits) still apply. Plain name/substring inputs stay at 200.
pub const MAX_SEARCH_SYNTAX_CHARS: usize = 1000;

/// The sentence `search_cards`', `list_printings`' and `list_holdings`' descriptions carry
/// about their one `compact` input (opt-in: the confirm-before-a-change rule needs the image
/// link, which a compact row leaves to the `links` template).
pub const COMPACT_HINT: &str = "Use `compact: true` for long listings: each card leaves out \
     its links (and its set name, where the row carries one), and the answer carries one \
     `links` object of URL templates (`card_page`, `card_image`; put a card's `id` in place of \
     `{id}`) instead. Before changing the collection, still show the user each card's image \
     link — built from `links.card_image` (never for a card marked `no_image: true`, which \
     has none) or read from a non-compact lookup.";

/// Most card rows a decklist read (`get_precon`, `get_deck`) returns; more sets `truncated`.
pub const MAX_LIST_CARDS: usize = 500;

/// The sentence `add_cards` / `remove_cards` / `change_card_printings`' descriptions end with:
/// the assistant previews the call first (`preview: true`, nothing written), shows the user the
/// exact cards — the image link included — with the resulting counts the preview returned, and
/// only then makes the real call, on the user's explicit confirmation.
pub const CARD_CONFIRMATION: &str = "First call this with preview: true (nothing is written), \
     then show the user the exact cards (name, set, collector number, quantity, foil or not, \
     image link) and the resulting counts the preview returned, and only call it without \
     preview after getting their explicit confirmation.";

/// The sentence every deck write tool's description ends with: the user sees the exact
/// change and confirms it first. The deck twin of [`CARD_CONFIRMATION`] (no image link is
/// required for a deck edit; the section and the deck are).
pub const DECK_CONFIRMATION: &str = "Only call this after showing the user exactly what \
     will change — for cards: name, set, collector number, quantity, foil or not, section, \
     and which deck — and getting their explicit confirmation.";

/// The sentence every deck-folder write tool's description ends with (the folder twin of
/// [`DECK_CONFIRMATION`]: these change what a folder is called or where a deck is filed,
/// never a card).
pub const FOLDER_CONFIRMATION: &str = "Only call this after showing the user exactly what \
     will change — which folder or deck, and its new name or place — and getting their \
     explicit confirmation.";
/// The sentence every deck **section** write tool's description ends with — the section
/// twin of [`DECK_CONFIRMATION`] (those tools change a section, not cards).
pub const SECTION_CONFIRMATION: &str = "Only call this after showing the user exactly what \
     will change — which deck and section, and its new name, place or flag — and getting \
     their explicit confirmation.";
/// The sentence every sealed-product write tool's description ends with: the assistant
/// previews the call first (`preview: true`), shows the user exactly which sealed products
/// change, on which list, with the preview's resulting counts, and confirms it first — the
/// sealed-product twin of [`CARD_CONFIRMATION`] (a product has no collector number
/// or image link to show).
pub const PRODUCT_CONFIRMATION: &str = "First call this with preview: true (nothing is \
     written), then show the user exactly which sealed products will change — name, set, \
     quantity, foil or not, and which list (collection or wish list) — and the resulting \
     counts the preview returned, and only call it without preview after getting their \
     explicit confirmation.";

/// The sentence `add_deck_to_collection`'s description ends with (neither a card-list nor a
/// folder change: the assistant previews the call first (`preview: true`), the user sees which
/// deck or precon and how many cards the preview says go into their collection, and that a
/// repeat adds them again, and confirms it first).
pub const COLLECTION_ADD_CONFIRMATION: &str = "First call this with preview: true (nothing is \
     added), then show the user which deck or precon and how many cards and copies the \
     preview says will be added to their collection, and that calling it again adds them \
     again, and only call it without preview after getting their explicit confirmation.";

/// What every tool call (and every resource read) runs with.
pub struct ToolContext<'a> {
    pub state: &'a AppState,
    pub principal: &'a McpPrincipal,
    pub links: &'a Links,
    /// The decks in play against the caller's assistant, resolved once for this call
    /// ([`DeckSeal`]): the dispatch has already refused a call naming one; a listing or a fold
    /// across the caller's decks consults it.
    pub seal: DeckSeal,
}

/// A tool-level failure: reported to the assistant as `isError: true` with this message.
#[derive(Debug)]
pub struct ToolFailure(pub String);

impl ToolFailure {
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl From<AppError> for ToolFailure {
    fn from(error: AppError) -> Self {
        Self(app_error_message(&error))
    }
}

/// The message an [`AppError`] reports to the assistant. An internal failure is logged
/// here and reported generically (its detail never leaves the server).
pub fn app_error_message(error: &AppError) -> String {
    if let AppError::Internal(detail) = error {
        tracing::error!(%detail, "MCP tool call failed");
    }
    error.to_string()
}

/// Resolve the optional `game` argument (default [`DEFAULT_GAME`]) to a known game slug.
pub fn resolve_game(game: Option<&str>) -> Result<String, ToolFailure> {
    let game = game
        .map(str::trim)
        .filter(|g| !g.is_empty())
        .unwrap_or(DEFAULT_GAME);
    require_game(game).map_err(|_| {
        let known: Vec<&str> = catalog::GAMES.iter().map(|g| g.id).collect();
        ToolFailure::new(format!(
            "unknown game '{game}'; supported games: {}",
            known.join(", ")
        ))
    })?;
    Ok(game.to_string())
}

/// A trimmed optional string argument; blank counts as absent.
pub fn trimmed(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|v| !v.is_empty())
}

/// Refuse a (trimmed) string argument longer than `max` characters — the schema's
/// `maxLength` restated, because a schema annotation is documentation, not enforcement.
pub fn check_len(field: &str, value: &str, max: usize) -> Result<(), ToolFailure> {
    if value.chars().count() > max {
        return Err(ToolFailure::new(format!(
            "{field} must be at most {max} characters"
        )));
    }
    Ok(())
}

/// Refuse a numeric argument outside `1..=max` — a `limit`, a `page` or a count — with the
/// one wording every tool uses (`"{field} must be between 1 and {max}"`); the schema's
/// `minimum` / `maximum` restated, as [`check_len`] restates `maxLength`. Returns the value.
pub fn check_range<T>(field: &str, value: T, max: T) -> Result<T, ToolFailure>
where
    T: Copy + PartialOrd + From<u8> + std::fmt::Display,
{
    if !(T::from(1)..=max).contains(&value) {
        return Err(ToolFailure::new(format!(
            "{field} must be between 1 and {max}"
        )));
    }
    Ok(value)
}

/// Each of a search tool's `queries`, trimmed and `1..=max_chars` characters long — one
/// blank or over-long query refuses the whole call (`"each query must be 1 to {max_chars}
/// characters"`). The count of queries is the caller's rule.
pub fn trimmed_queries(queries: &[String], max_chars: usize) -> Result<Vec<String>, ToolFailure> {
    queries
        .iter()
        .map(|query| {
            let query = query.trim();
            let chars = query.chars().count();
            if chars == 0 || chars > max_chars {
                return Err(ToolFailure::new(format!(
                    "each query must be 1 to {max_chars} characters"
                )));
            }
            Ok(query.to_string())
        })
        .collect()
}

/// A required string argument, trimmed: blank is `"{field} must not be empty"` (the REST
/// cores' own wording) and over `max` characters is [`check_len`]'s refusal.
pub fn required<'a>(field: &str, value: &'a str, max: usize) -> Result<&'a str, ToolFailure> {
    let value = trimmed(Some(value))
        .ok_or_else(|| ToolFailure::new(format!("{field} must not be empty")))?;
    check_len(field, value, max)?;
    Ok(value)
}

/// An item's required id argument (`card_id`, `product_id`, …), trimmed: blank is
/// `"every item needs a {field}"` and over `max` characters is [`check_len`]'s refusal — one
/// item like that refuses the whole call, before anything is written.
pub fn item_id<'a>(field: &str, value: &'a str, max: usize) -> Result<&'a str, ToolFailure> {
    let id = trimmed(Some(value))
        .ok_or_else(|| ToolFailure::new(format!("every item needs a {field}")))?;
    check_len(field, id, max)?;
    Ok(id)
}

/// A `deck_id` argument as the internal id (`1..=i32::MAX`).
pub fn resolve_deck_id(deck_id: i64) -> Result<i32, ToolFailure> {
    i32::try_from(deck_id)
        .ok()
        .filter(|id| *id >= 1)
        .ok_or_else(|| ToolFailure::new("deck_id must be a positive integer"))
}

/// A `folder_id` argument as the internal id (`1..=i32::MAX`).
pub fn resolve_folder_id(folder_id: i64) -> Result<i32, ToolFailure> {
    i32::try_from(folder_id)
        .ok()
        .filter(|id| *id >= 1)
        .ok_or_else(|| ToolFailure::new("folder_id must be a positive integer"))
}

/// One read for a batch of cards by external id (`game`-scoped), keyed by that id. An id
/// the catalog does not hold is simply absent — the caller's per-item error.
pub async fn cards_by_external_id(
    state: &AppState,
    game: &str,
    ids: Vec<String>,
) -> Result<HashMap<String, card::Model>, ToolFailure> {
    Ok(Card::find()
        .filter(card::Column::Game.eq(game))
        .filter(card::Column::ExternalId.is_in(ids))
        .all(&state.db)
        .await
        .map_err(|e| ToolFailure::from(AppError::from(e)))?
        .into_iter()
        .map(|card| (card.external_id.clone(), card))
        .collect())
}

/// The JSON Schema of a tool's input type (draft 2020-12, as the MCP spec requires), with
/// the generator's noise stripped ([`strip_schema_noise`]). rmcp caches the generated schema
/// per type; the stripped copy is a fresh `Arc`, and it is what `tools/list` serves.
pub fn input_schema<T: JsonSchema + 'static>() -> Arc<JsonObject> {
    let mut schema = rmcp::handler::server::common::schema_for_type::<T>()
        .as_ref()
        .clone();
    strip_schema_noise(&mut schema);
    Arc::new(schema)
}

/// The integer `format` annotations schemars writes from a Rust type (`u32` → `uint32`, …):
/// they say how the server stores a number, never what the model may send (`minimum` /
/// `maximum` carry that), so they are stripped.
const INTEGER_FORMATS: &[&str] = &[
    "int", "uint", "int8", "uint8", "int16", "uint16", "int32", "uint32", "int64", "uint64",
    "int128", "uint128",
];

/// Drop what a generated input schema spends tokens on and tells the model nothing — the one
/// seam every tool's schema passes through ([`input_schema`]), so `tools/list` stays lean:
///
/// - the root `$schema` keyword: since the 2025-11-25 spec ("JSON Schema Usage"), a schema
///   without one **is** JSON Schema 2020-12, the dialect rmcp generates;
/// - the root `title` (the Rust type's name, e.g. `"ImportCollectionInput"`) and any `title`
///   directly on a `$defs` entry;
/// - `"default": null` anywhere (schemars' marker on an `Option` field: absent already means
///   none, and the property not being `required` says it may be left out);
/// - an integer `format` (`uint32`, `int64`, …) on an integer schema.
///
/// Property names, `required`, `type`, `enum` / `const`, `minimum` / `maximum`, lengths,
/// `$ref`s and every description are untouched, so the keys `refuse_undeclared_arguments`
/// reads, the deck seal's schema walk and `play_action`'s `Action` mirror see what they did.
pub fn strip_schema_noise(schema: &mut JsonObject) {
    schema.remove("$schema");
    schema.remove("title");
    if let Some(serde_json::Value::Object(defs)) = schema.get_mut("$defs") {
        for def in defs.values_mut() {
            if let serde_json::Value::Object(def) = def {
                def.remove("title");
            }
        }
    }
    strip_keywords(schema);
}

/// [`strip_schema_noise`]'s recursive part: `"default": null` and integer `format`s, at any
/// depth. A key is only removed when its value is the noise itself — a property *named*
/// `default` or `format` (import_deck has a `format`) maps to a schema object, never to
/// `null` or a format string, so it is never touched.
fn strip_keywords(schema: &mut JsonObject) {
    if schema
        .get("default")
        .is_some_and(serde_json::Value::is_null)
    {
        schema.remove("default");
    }
    let integer_format = schema
        .get("format")
        .and_then(serde_json::Value::as_str)
        .is_some_and(|format| INTEGER_FORMATS.contains(&format))
        && is_integer_type(schema.get("type"));
    if integer_format {
        schema.remove("format");
    }
    for value in schema.values_mut() {
        strip_value(value);
    }
}

fn strip_value(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::Object(map) => strip_keywords(map),
        serde_json::Value::Array(items) => items.iter_mut().for_each(strip_value),
        _ => {}
    }
}

/// `"type": "integer"`, or a type list that includes it (`["integer", "null"]`).
fn is_integer_type(kind: Option<&serde_json::Value>) -> bool {
    match kind {
        Some(serde_json::Value::String(kind)) => kind == "integer",
        Some(serde_json::Value::Array(kinds)) => kinds.iter().any(|k| k == "integer"),
        _ => false,
    }
}

/// Annotations for a read-only tool over the closed catalog / the user's own data
/// (`openWorldHint: false`: it reads this server's database and nothing else).
pub fn read_only(title: &str) -> ToolAnnotations {
    ToolAnnotations::with_title(title)
        .read_only(true)
        .open_world(false)
}

/// Annotations for a write tool. None is marked idempotent (`idempotentHint: false`): the
/// card writes apply deltas and a repeated `create_deck` makes a second deck, so a repeat is
/// never assumed safe. A tool
/// that can lose stored data — a removal, a deletion, `update_deck` overwriting or clearing
/// a name, format or description — is `destructive`; one that only adds or relocates is not.
pub fn write(title: &str, destructive: bool) -> ToolAnnotations {
    ToolAnnotations::with_title(title)
        .read_only(false)
        .destructive(destructive)
        .idempotent(false)
        .open_world(false)
}

/// [`write`]'s annotations for a tool that, on some inputs, has the server fetch from a
/// third-party host the user names — `import_collection` / `import_deck` with a `url` (an
/// Archidekt or Moxfield link) — so `openWorldHint: true`. Every other tool reads and writes
/// this server's own data only.
pub fn write_open_world(title: &str, destructive: bool) -> ToolAnnotations {
    write(title, destructive).open_world(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_deck_id_must_fit_the_internal_id() {
        assert_eq!(resolve_deck_id(1).ok(), Some(1));
        assert_eq!(resolve_deck_id(i64::from(i32::MAX)).ok(), Some(i32::MAX));
        for bad in [0, -1, i64::from(i32::MAX) + 1, i64::MIN, i64::MAX] {
            assert!(resolve_deck_id(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_range_is_one_to_max_inclusive() {
        assert_eq!(check_range("limit", 1u8, 50).ok(), Some(1));
        assert_eq!(check_range("limit", 50u8, 50).ok(), Some(50));
        assert_eq!(
            check_range("limit", 0u8, 50).expect_err("zero").0,
            "limit must be between 1 and 50"
        );
        assert!(check_range("page", 10_001u32, 10_000).is_err());
        assert!(check_range("cards_seen", -1i64, 30).is_err());
    }

    #[test]
    fn each_query_is_trimmed_and_bounded() {
        let queries = [" bolt ".to_string(), "é".repeat(4)];
        assert_eq!(
            trimmed_queries(&queries, 4).ok(),
            Some(vec!["bolt".to_string(), "é".repeat(4)])
        );
        for bad in [["  ".to_string()], ["fives".to_string()]] {
            assert_eq!(
                trimmed_queries(&bad, 4).expect_err("refused").0,
                "each query must be 1 to 4 characters"
            );
        }
        assert_eq!(trimmed_queries(&[], 4).ok(), Some(vec![]));
    }

    #[test]
    fn a_required_argument_is_trimmed_and_bounded() {
        assert_eq!(required("name", "  Tokens ", 100).ok(), Some("Tokens"));
        let blank = required("name", "   ", 100).expect_err("blank");
        assert_eq!(blank.0, "name must not be empty");
        assert!(required("name", &"s".repeat(101), 100).is_err());
        assert!(required("name", &"é".repeat(100), 100).is_ok());
    }

    #[test]
    fn the_schema_noise_is_stripped_and_nothing_else() {
        let mut schema = serde_json::json!({
            "$schema": "https://json-schema.org/draft/2020-12/schema",
            "title": "SomeInput",
            "type": "object",
            "required": ["items"],
            "properties": {
                "limit": {
                    "default": null, "description": "Page size.", "format": "uint32",
                    "minimum": 1, "maximum": 100, "type": "integer"
                },
                "deck_id": { "format": "int64", "type": ["integer", "null"] },
                "ratio": { "format": "double", "type": "number" },
                "when": { "format": "date", "type": "string" },
                "dry": { "default": false, "type": "boolean" },
                "format": { "default": null, "enum": ["text", "csv"], "type": "string" },
                "default": { "type": "string", "title": "kept: not a $defs entry" },
                "items": { "items": { "$ref": "#/$defs/Item" }, "type": "array" }
            },
            "$defs": {
                "Item": {
                    "title": "Item",
                    "properties": { "n": { "default": null, "format": "uint8", "type": "integer" } },
                    "type": "object"
                },
                "Kind": { "oneOf": [{ "const": "a", "type": "string" }] }
            }
        })
        .as_object()
        .cloned()
        .expect("an object");
        strip_schema_noise(&mut schema);
        assert_eq!(
            serde_json::Value::Object(schema),
            serde_json::json!({
                "type": "object",
                "required": ["items"],
                "properties": {
                    "limit": {
                        "description": "Page size.", "minimum": 1, "maximum": 100,
                        "type": "integer"
                    },
                    "deck_id": { "type": ["integer", "null"] },
                    "ratio": { "format": "double", "type": "number" },
                    "when": { "format": "date", "type": "string" },
                    "dry": { "default": false, "type": "boolean" },
                    "format": { "enum": ["text", "csv"], "type": "string" },
                    "default": { "type": "string", "title": "kept: not a $defs entry" },
                    "items": { "items": { "$ref": "#/$defs/Item" }, "type": "array" }
                },
                "$defs": {
                    "Item": {
                        "properties": { "n": { "type": "integer" } },
                        "type": "object"
                    },
                    "Kind": { "oneOf": [{ "const": "a", "type": "string" }] }
                }
            })
        );
    }

    /// The served schemas are the stripped ones: no tool's input schema carries the noise.
    #[test]
    fn every_served_input_schema_is_stripped() {
        for tool in crate::mcp::server::tool_list() {
            let schema = serde_json::to_string(&*tool.input_schema).expect("serializes");
            assert!(!tool.input_schema.contains_key("$schema"), "{}", tool.name);
            assert!(!tool.input_schema.contains_key("title"), "{}", tool.name);
            assert!(!schema.contains("\"default\":null"), "{}", tool.name);
            for format in INTEGER_FORMATS {
                assert!(
                    !schema.contains(&format!("\"format\":\"{format}\"")),
                    "{}: {format}",
                    tool.name
                );
            }
            assert_eq!(
                tool.input_schema.get("type").and_then(|t| t.as_str()),
                Some("object"),
                "{}",
                tool.name
            );
        }
    }

    #[test]
    fn a_folder_id_must_fit_the_internal_id() {
        assert_eq!(resolve_folder_id(1).ok(), Some(1));
        assert_eq!(resolve_folder_id(i64::from(i32::MAX)).ok(), Some(i32::MAX));
        for bad in [0, -1, i64::from(i32::MAX) + 1, i64::MIN, i64::MAX] {
            let failure = resolve_folder_id(bad).expect_err("out of range");
            assert!(failure.0.contains("folder_id"), "{bad}");
        }
    }
}
