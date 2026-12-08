//! `list_decks` / `get_deck`: the caller's decks, through the deck page's cores
//! ([`crate::handlers::decks::user_decks`], [`crate::handlers::decks::load_deck`],
//! [`crate::handlers::decks::deck_detail`], and the `/legality` read's
//! `load_analysis` + `analyse_legality`).
//!
//! Every deck tool loads the deck first ([`load_deck`]): a deck that is not the caller's,
//! another game's or unknown is the same `"deck not found"` — never an existence oracle.
//! With a `handle`, both read another player's **public** decks instead, through the public
//! routes' own cores (`public_decks_for`, `GET /api/u/{handle}/decks`, and
//! `load_public_deck`, `GET /api/u/{handle}/decks/{deck_id}`): a private deck and an unknown
//! handle answer exactly as an unknown deck does.
//! Also home to the deck shapes the write tools answer with ([`DeckSummary`],
//! [`SectionSummary`]).

use std::collections::HashMap;

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use sea_orm::prelude::DateTimeUtc;
use serde::{Deserialize, Serialize};

use crate::auth::username::handle_of;
use crate::entities::deck;
use crate::handlers::decks::{
    DeckDetail, DeckIssueStatus, DeckResponse, DeckRuleViolation, analyse_legality, deck_detail,
    deck_header, load_analysis, load_deck, user_decks,
};

use crate::handlers::sharing::decks::{load_public_deck, public_decks_for};

use super::super::dto::{CardLine, Links, truncate_chars};
use super::deck_sections::find_by_name;
use super::public_profile::{PublicSurface, not_public, public_handle};
use super::{
    MAX_LIST_CARDS, ToolContext, ToolFailure, check_len, input_schema, read_only, resolve_deck_id,
    resolve_game, trimmed,
};

pub const LIST_NAME: &str = "list_decks";
pub const GET_NAME: &str = "get_deck";
/// Most decks `list_decks` returns; more sets `truncated`.
pub const MAX_DECKS_LISTED: usize = 100;
/// In `list_decks`, a deck description longer than this many characters is cut (with an
/// ellipsis); every other deck tool returns it whole.
pub const MAX_DESCRIPTION_CHARS: usize = 200;
/// Longest `list_decks` `query`, in characters (after trimming).
pub const MAX_QUERY_CHARS: usize = 200;
/// Longest section name, in characters (the deck rule).
pub const MAX_SECTION_CHARS: usize = crate::handlers::decks::MAX_SECTION_NAME;

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct ListDecksInput {
    /// Only the decks whose name contains every word of this (case-insensitive), e.g.
    /// "dragon tribal".
    #[schemars(length(max = 200))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub query: Option<String>,
    /// Another player's public handle (e.g. "alice-0001"): list their **public** decks
    /// instead of the user's own. Omit for the user's own decks.
    #[schemars(length(max = 25))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub handle: Option<String>,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct GetDeckInput {
    /// The deck's `deck_id`, as returned by list_decks (with the same `handle`, for
    /// another player's public deck).
    #[schemars(range(min = 1))]
    pub deck_id: i64,
    /// Another player's public handle (e.g. "alice-0001"): read their **public** deck
    /// `deck_id` instead of one of the user's own. Omit for the user's own decks.
    #[schemars(length(max = 25))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub handle: Option<String>,
    /// Only list the cards of this section (a section name, case-insensitive).
    #[schemars(length(max = 100))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub section: Option<String>,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

/// One of the caller's decks, as the deck tools report it.
#[derive(Debug, Serialize)]
pub struct DeckSummary {
    /// The id every other deck tool takes.
    pub deck_id: i32,
    pub name: String,
    pub format: Option<String>,
    /// The whole description, except in list_decks (cut to 200 characters there).
    pub description: Option<String>,
    /// Copies in the deck (regular + foil), maybeboard excluded.
    pub card_count: i64,
    /// WUBRG letters: the command zone's when it has one, else the deck's; `[]`
    /// colourless, `null` when there is nothing to read a colour off.
    pub color_identity: Option<Vec<String>>,
    /// The names of the command zone's cards (the section named "Commander"), up to four;
    /// empty when the deck's format has no command zone (a Modern deck's "Commander" section
    /// is just part of the deck).
    pub commanders: Vec<String>,
    /// Estimated USD value, maybeboard excluded (`null` when nothing is priced).
    pub value_usd: Option<String>,
    pub is_public: bool,
    pub updated_at: DateTimeUtc,
    /// An absolute link to the deck's page on the site.
    pub url: String,
    /// The folder the deck is filed under (a `folder_id` from list_deck_folders), or `null`
    /// when it is in none.
    pub folder_id: Option<i32>,
}

impl DeckSummary {
    /// The deck's header, its description whole (`list_decks` cuts it itself).
    pub fn new(links: &Links, deck: DeckResponse) -> Self {
        Self {
            url: links.deck_page(&deck.game, deck.id),
            deck_id: deck.id,
            name: deck.name,
            format: deck.format,
            description: deck.description,
            card_count: deck.card_count,
            color_identity: deck.color_identity,
            commanders: deck.commanders.into_iter().map(|c| c.name).collect(),
            value_usd: deck.value_usd,
            is_public: deck.is_public,
            updated_at: deck.updated_at,
            folder_id: deck.folder_id,
        }
    }

    /// The header of one deck row ([`deck_header`], the deck list's own shaping).
    pub async fn of(ctx: &ToolContext<'_>, deck: &deck::Model) -> Result<Self, ToolFailure> {
        Ok(Self::new(
            ctx.links,
            deck_header(&ctx.state.db, deck).await?,
        ))
    }
}

/// One section of a deck: every section, in order, empty ones included.
#[derive(Debug, Clone, Serialize)]
pub struct SectionSummary {
    pub name: String,
    /// The section's sort key: sections are listed by it, lowest first (ties keep their
    /// creation order).
    pub position: i32,
    /// The section sits outside the deck (it counts toward nothing).
    pub is_maybeboard: bool,
    /// Copies (regular + foil) in the section.
    pub card_count: i64,
}

/// Every section of a deck's detail, with its copy count.
pub fn section_summaries(detail: &DeckDetail) -> Vec<SectionSummary> {
    let mut counts: HashMap<i32, i64> = HashMap::new();
    for entry in &detail.cards {
        *counts.entry(entry.section_id).or_default() +=
            i64::from(entry.quantity) + i64::from(entry.foil_quantity);
    }
    detail
        .sections
        .iter()
        .map(|section| SectionSummary {
            name: section.name.clone(),
            position: section.position,
            is_maybeboard: section.is_maybeboard,
            card_count: counts.get(&section.id).copied().unwrap_or(0),
        })
        .collect()
}

#[derive(Debug, Serialize)]
pub struct ListDecksOutput {
    /// Most recently updated first.
    pub decks: Vec<DeckSummary>,
    /// Whether more decks matched than were returned (narrow with `query`).
    pub truncated: bool,
}

#[derive(Debug, Serialize)]
pub struct GetDeckOutput {
    pub deck: DeckSummary,
    pub sections: Vec<SectionSummary>,
    /// The deck's cards (only `section`'s when one was named), by name.
    pub cards: Vec<DeckCardLine>,
    /// Whether there were more card rows than were returned.
    pub truncated: bool,
    /// The cards being considered, outside the deck.
    pub maybeboard: MaybeboardSummary,
    /// The deck's legality in its format; `null` when the format is not one legality is
    /// tracked for (or the deck has none).
    pub legality: Option<LegalitySummary>,
}

/// One card row of a deck: one printing in one section.
#[derive(Debug, Serialize)]
pub struct DeckCardLine {
    #[serde(flatten)]
    pub card: CardLine,
    pub section: String,
    /// Regular (non-foil) copies.
    pub quantity: i32,
    /// Foil copies.
    pub foil_quantity: i32,
}

#[derive(Debug, Serialize)]
pub struct MaybeboardSummary {
    pub card_count: i64,
    pub value_usd: Option<String>,
}

/// A deck's legality verdict, compact (the `/legality` read without per-printing statuses).
#[derive(Debug, Serialize)]
pub struct LegalitySummary {
    /// The format it was judged against, e.g. "Commander".
    pub format: String,
    /// No card issues and no error-severity violation.
    pub legal: bool,
    /// The offending cards, most severe first.
    pub issues: Vec<LegalityIssue>,
    /// Deck-wide construction breaches (size, command zone, colour identity).
    pub violations: Vec<DeckRuleViolation>,
    /// Cards with no legality data (not counted as issues).
    pub unknown_count: i64,
}

#[derive(Debug, Serialize)]
pub struct LegalityIssue {
    pub name: String,
    pub status: DeckIssueStatus,
    /// Copies of that name in the deck.
    pub quantity: i64,
}

pub fn list_tool() -> Tool {
    Tool::new(
        LIST_NAME,
        "List the user's decks, most recently updated first (up to 100): name, format, card \
         count, colours, commanders, value and the description (cut to 200 characters; \
         get_deck returns it whole). `query` keeps only the decks whose name contains every \
         one of its words. `truncated: true` means more decks matched than were returned — \
         narrow with `query` (a word of the deck's name) to reach the others. Use a deck's \
         `deck_id` with get_deck and the deck write tools. A deck's `folder_id` is the \
         folder it is filed under (list_deck_folders names them), `null` for none. With \
         `handle` (another player's public handle, e.g. \"alice-0001\") it lists that \
         player's public decks instead — read-only to you: pass the same `handle` to \
         get_deck, `url` is the public page and `folder_id` is always null; an unknown \
         handle and one with no public deck answer the same not-found.",
        input_schema::<ListDecksInput>(),
    )
    .with_title("List decks")
    .with_annotations(read_only("List decks"))
}

pub fn get_tool() -> Tool {
    Tool::new(
        GET_NAME,
        "Read one of the user's decks: its header (name, format and the whole description — \
         update_deck replaces a description whole, so edit this text, never a cut one), its \
         sections (in order, with copy counts), its cards \
         (each row one printing in one section, with regular and foil counts; up to 500, or \
         only `section`'s), the maybeboard's totals and the deck's legality in its format. \
         The command zone is the section named \"Commander\" — in a format with a command \
         zone the deck's commander, colours and legality are read from it; \"Sideboard\" is \
         the sideboard and a maybeboard section sits outside the deck. A card's `id` is the `card_id` the other tools take; \
         search_cards or list_printings give its links. With `handle` (another player's \
         public handle) it reads that player's public deck `deck_id` (from list_decks with \
         the same `handle`) — the same read, its `url` the public page; a private, unknown \
         or other player's deck is the same \"deck not found\".",
        input_schema::<GetDeckInput>(),
    )
    .with_title("Get deck")
    .with_annotations(read_only("Get deck"))
}

pub async fn list(
    ctx: &ToolContext<'_>,
    input: ListDecksInput,
) -> Result<ListDecksOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let query = trimmed(input.query.as_deref());
    if let Some(query) = query {
        check_len("query", query, MAX_QUERY_CHARS)?;
    }
    let handle = public_handle(input.handle.as_deref())?;
    let decks = match handle {
        None => user_decks(ctx.state, ctx.principal.user.id, &game, query).await?,
        // Another player's public decks, through the public list's own core (across games,
        // newest first), narrowed to the game and the name words here.
        Some(handle) => public_decks_for(ctx.state, handle)
            .await
            .map_err(not_public(handle, &game, PublicSurface::Decks))?
            .into_iter()
            .filter(|deck| deck.game == game)
            .filter(|deck| query.is_none_or(|q| name_has_every_word(&deck.name, q)))
            .collect(),
    };
    let truncated = decks.len() > MAX_DECKS_LISTED;
    Ok(ListDecksOutput {
        decks: decks
            .into_iter()
            .take(MAX_DECKS_LISTED)
            .map(|deck| {
                let mut summary = DeckSummary::new(ctx.links, deck);
                if let Some(handle) = handle {
                    summary = summary.public(ctx.links, handle);
                }
                summary.description = summary
                    .description
                    .map(|d| truncate_chars(&d, MAX_DESCRIPTION_CHARS));
                summary
            })
            .collect(),
        truncated,
    })
}

/// Whether `name` contains every whitespace-separated word of `query`, ignoring case — the
/// deck list's `every_word_matches` filter, applied to the public list (which the public
/// core returns whole).
fn name_has_every_word(name: &str, query: &str) -> bool {
    let name = name.to_lowercase();
    query
        .split_whitespace()
        .all(|word| name.contains(&word.to_lowercase()))
}

pub async fn get(ctx: &ToolContext<'_>, input: GetDeckInput) -> Result<GetDeckOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let deck_id = resolve_deck_id(input.deck_id)?;
    let section = trimmed(input.section.as_deref());
    if let Some(section) = section {
        check_len("section", section, MAX_SECTION_CHARS)?;
    }

    let handle = public_handle(input.handle.as_deref())?;

    let (deck, owner_handle) = match handle {
        None => (
            load_deck(ctx.state, ctx.principal.user.id, &game, deck_id).await?,
            handle_of(&ctx.principal.user),
        ),
        // Another player's public deck, through the public read's own gate: an unknown
        // handle, a private deck and another game's are the one "deck not found".
        Some(handle) => {
            let (owner, deck) = load_public_deck(ctx.state, handle, deck_id).await?;
            if deck.game != game {
                return Err(ToolFailure::new("deck not found"));
            }
            (deck, handle_of(&owner))
        }
    };
    let detail = deck_detail(ctx.state, &deck, owner_handle.clone()).await?;
    let only = match section {
        Some(name) => Some(
            find_by_name(&detail.sections, name, |s| &s.name)
                .map_err(ToolFailure::new)?
                .map(|s| s.id)
                .ok_or_else(|| {
                    let names: Vec<&str> =
                        detail.sections.iter().map(|s| s.name.as_str()).collect();
                    ToolFailure::new(format!(
                        "this deck has no section named '{name}'; its sections are: {}",
                        names.join(", ")
                    ))
                })?,
        ),
        None => None,
    };
    let legality = analyse_legality(
        deck.format.as_deref(),
        &load_analysis(ctx.state, deck.id).await?,
    )
    .map(|verdict| LegalitySummary {
        format: verdict.format_label,
        legal: verdict.legal,
        issues: verdict
            .issues
            .into_iter()
            .map(|issue| LegalityIssue {
                name: issue.name,
                status: issue.status,
                quantity: issue.quantity,
            })
            .collect(),
        violations: verdict.violations,
        unknown_count: verdict.unknown_count,
    });

    let mut header = DeckSummary::of(ctx, &deck).await?;
    if let (Some(_), Some(owner)) = (handle, owner_handle.as_deref()) {
        header = header.public(ctx.links, owner);
    }
    // The deck page's own figures: the summary over the deck proper.
    header.card_count = detail.summary.total_cards;
    header.value_usd = detail.summary.total_value_usd.clone();
    let sections = section_summaries(&detail);
    let section_names: HashMap<i32, String> = detail
        .sections
        .iter()
        .map(|s| (s.id, s.name.clone()))
        .collect();

    let DeckDetail {
        cards,
        maybeboard_summary,
        ..
    } = detail;
    let mut rows = cards
        .into_iter()
        .filter(|entry| only.is_none_or(|id| entry.section_id == id))
        .peekable();
    let mut lines = Vec::new();
    while lines.len() < MAX_LIST_CARDS {
        let Some(entry) = rows.next() else { break };
        lines.push(DeckCardLine {
            section: section_names
                .get(&entry.section_id)
                .cloned()
                .unwrap_or_default(),
            card: CardLine::from(entry.card),
            quantity: entry.quantity,
            foil_quantity: entry.foil_quantity,
        });
    }
    let truncated = rows.peek().is_some();

    Ok(GetDeckOutput {
        deck: header,
        sections,
        cards: lines,
        truncated,
        maybeboard: MaybeboardSummary {
            card_count: maybeboard_summary.total_cards,
            value_usd: maybeboard_summary.total_value_usd,
        },
        legality,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_public_deck_name_matches_every_query_word_in_any_case_and_order() {
        assert!(name_has_every_word("Dragon Tribal", "tribal DRAGON"));
        assert!(name_has_every_word("Dragon Tribal", "  drag  "));
        assert!(!name_has_every_word("Dragon Tribal", "dragon elves"));
        assert!(name_has_every_word("Anything", ""));
    }
}
