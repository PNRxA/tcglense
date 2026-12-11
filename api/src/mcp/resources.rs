//! MCP resources: the caller's own decks, and nothing else (`resources/list`,
//! `resources/templates/list`, `resources/read`).
//!
//! A deck is `tcglense://deck/{deck_id}` — the id alone names it, as it does for every deck
//! tool (one game today; the tools' default — pinned by the `one_game_so_every_deck_is_covered`
//! test, so a second game fails `cargo test` instead of hiding its decks). A read calls the `get_deck` tool's own core
//! ([`decks::get`]: `load_deck`, `deck_detail`, the same card cap and legality summary) and
//! serialises the tool's own output type, so the resource and the tool cannot drift; the
//! list is the `list_decks` tool's core ([`decks::list`]), its first page only.
//!
//! A foreign deck, an unknown one, a malformed id and any other URI are one indistinguishable
//! "resource not found" (`ErrorData::resource_not_found`: `-32002`, which the SDK answers as
//! `-32602` to a 2026-07-28 peer) — the deck tools' "deck not found" rule. A deck in play
//! against the caller's assistant at the online table is the one other answer: the deck seal's
//! refusal (`mcp::seal`, `-32600`, never "not found"), and the list shows it as in play with no
//! card count. Reads never write,
//! need only read scope, and ride the endpoint's HTTP-layer limiters like every request;
//! they do no Analytics- or Import-class work. Results carry `cacheScope: private` (they are
//! one user's data) with no freshness (`ttlMs: 0`); the SDK strips both for a legacy peer.

use rmcp::{
    ErrorData,
    model::{
        CacheScope, ListResourceTemplatesResult, ListResourcesResult, ReadResourceResult, Resource,
        ResourceContents, ResourceTemplate,
    },
};

use super::tools::decks::{self, GetDeckInput, ListDecksInput, ListedDeck, MAX_DECKS_LISTED};
use super::tools::{ToolContext, ToolFailure};

/// What a deck resource's URI starts with.
pub const DECK_URI_PREFIX: &str = "tcglense://deck/";

/// The one resource template.
pub const DECK_URI_TEMPLATE: &str = "tcglense://deck/{deck_id}";

/// The one answer for every URI that is not one of the caller's decks.
pub const NOT_FOUND: &str = "resource not found";

const JSON: &str = "application/json";

/// `load_deck`'s message for a deck that is not the caller's (or unknown): the one failure of
/// the `get_deck` core that is "not found" rather than an internal error. The HTTP suite pins
/// that a foreign deck reads as [`NOT_FOUND`], so a reworded message cannot slip through.
const DECK_NOT_FOUND: &str = "deck not found";

/// The URI of deck `deck_id`.
pub fn deck_uri(deck_id: i32) -> String {
    format!("{DECK_URI_PREFIX}{deck_id}")
}

/// The deck id a URI names — only in its canonical form (`tcglense://deck/` and a positive
/// decimal id with no sign, padding or anything after it); anything else is `None`.
pub fn parse_deck_uri(uri: &str) -> Option<i32> {
    let id = uri.strip_prefix(DECK_URI_PREFIX)?;
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let id: i32 = id.parse().ok()?;
    (id >= 1 && deck_uri(id) == uri).then_some(id)
}

fn not_found() -> ErrorData {
    ErrorData::resource_not_found(NOT_FOUND, None)
}

/// A core's failure that is not "not found": already logged (an internal error) and reported
/// generically.
fn internal(ToolFailure(message): ToolFailure) -> ErrorData {
    ErrorData::internal_error(message, None)
}

/// `resources/list`: the caller's decks — `list_decks`' first page, most recently updated
/// first, capped at [`MAX_DECKS_LISTED`] with no cursor (the rest stay reachable through
/// `list_decks` and by URI). Never the catalog.
pub async fn list(ctx: &ToolContext<'_>) -> Result<ListResourcesResult, ErrorData> {
    let page = decks::list(
        ctx,
        ListDecksInput {
            query: None,
            handle: None,
            folder_id: None,
            limit: Some(MAX_DECKS_LISTED),
            page: None,
            game: None,
        },
    )
    .await
    .map_err(internal)?;
    Ok(
        ListResourcesResult::with_all_items(page.decks.iter().map(deck_resource).collect())
            .with_ttl_ms(0)
            .with_cache_scope(CacheScope::Private),
    )
}

/// One listed deck: its name, a short description (format and card count — or, for a deck in
/// play against the caller's assistant, only that it is) and the JSON type.
fn deck_resource(deck: &ListedDeck) -> Resource {
    let format = deck.format().unwrap_or("No format");
    let description = match deck {
        ListedDeck::Full(deck) => {
            let copies = if deck.card_count == 1 {
                "card"
            } else {
                "cards"
            };
            format!("{format} deck, {} {copies}", deck.card_count)
        }
        ListedDeck::InPlay(deck) => format!(
            "{format} deck, in play against you at play table {} (readable when that game ends)",
            deck.room_code
        ),
    };
    Resource::new(deck_uri(deck.deck_id()), deck.name().to_string())
        .with_title(deck.name().to_string())
        .with_description(description)
        .with_mime_type(JSON)
}

/// `resources/templates/list`: exactly the deck template — no card, precon or set templates
/// (those reads stay tools).
pub fn templates() -> ListResourceTemplatesResult {
    ListResourceTemplatesResult::with_all_items(vec![
        ResourceTemplate::new(DECK_URI_TEMPLATE, "deck")
            .with_title("Deck")
            .with_description(
                "One of your decks, as get_deck reads it: header, sections, cards (up to 500), \
                 maybeboard totals and legality. deck_id comes from list_decks.",
            )
            .with_mime_type(JSON),
    ])
    .with_ttl_ms(0)
    .with_cache_scope(CacheScope::Private)
}

/// `resources/read`: one of the caller's decks, as the `get_deck` tool's structured output
/// (one `application/json` text item).
pub async fn read(ctx: &ToolContext<'_>, uri: &str) -> Result<ReadResourceResult, ErrorData> {
    let deck_id = parse_deck_uri(uri).ok_or_else(not_found)?;
    // The deck seal (`mcp::seal`), as the tool dispatch applies it to a `deck_id` argument: a
    // deck in play against the caller's assistant is refused, never "not found".
    ctx.seal
        .check(deck_id)
        .map_err(|ToolFailure(message)| ErrorData::invalid_request(message, None))?;
    let input = GetDeckInput {
        deck_id: i64::from(deck_id),
        handle: None,
        section: None,
        game: None,
    };
    let output = match decks::get(ctx, input).await {
        Ok(output) => output,
        // `load_deck`'s one answer for a foreign, other-game or unknown deck.
        Err(ToolFailure(message)) if message == DECK_NOT_FOUND => return Err(not_found()),
        Err(failure) => return Err(internal(failure)),
    };
    let text = serde_json::to_string(&output)
        .map_err(|e| ErrorData::internal_error(format!("serialize resource: {e}"), None))?;
    Ok(
        ReadResourceResult::new(vec![ResourceContents::text(text, uri).with_mime_type(JSON)])
            .with_ttl_ms(0)
            .with_cache_scope(CacheScope::Private),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_canonical_deck_uri_names_a_deck() {
        assert_eq!(parse_deck_uri("tcglense://deck/1"), Some(1));
        assert_eq!(parse_deck_uri("tcglense://deck/2147483647"), Some(i32::MAX));
        assert_eq!(parse_deck_uri(&deck_uri(42)), Some(42));
        for bad in [
            "tcglense://deck/",
            "tcglense://deck/0",
            "tcglense://deck/007",
            "tcglense://deck/-1",
            "tcglense://deck/+1",
            "tcglense://deck/1 ",
            "tcglense://deck/1/",
            "tcglense://deck/1?x=1",
            "tcglense://deck/1#a",
            "tcglense://deck/abc",
            "tcglense://deck/2147483648",
            "tcglense://deck/{deck_id}",
            "TCGLENSE://deck/1",
            "tcglense://Deck/1",
            "tcglense://card/1",
            "https://example.com/deck/1",
            "",
        ] {
            assert_eq!(parse_deck_uri(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_one_template_is_the_deck_uri_and_results_are_private() {
        let templates = templates();
        assert_eq!(templates.resource_templates.len(), 1);
        let template = &templates.resource_templates[0];
        assert_eq!(template.uri_template, DECK_URI_TEMPLATE);
        assert_eq!(template.mime_type.as_deref(), Some(JSON));
        assert!(DECK_URI_TEMPLATE.starts_with(DECK_URI_PREFIX));
        assert_eq!(templates.cache_scope, Some(CacheScope::Private));
        assert_eq!(not_found().code, rmcp::model::ErrorCode::RESOURCE_NOT_FOUND);
    }

    #[test]
    fn one_game_so_every_deck_is_covered() {
        assert_eq!(
            crate::catalog::GAMES.len(),
            1,
            "`resources::list` and `read` pass `game: None` (the default game), which is \
             \"all the caller's decks\" only while there is one game: with a second game they \
             must cover every game (and the deck URI may need to name the game)"
        );
    }
}
