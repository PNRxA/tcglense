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
//! `list_decks` pages (and, for the user's own decks, narrows to one folder) in memory over
//! the list core's whole answer — the deck list has no paged core, and a user holds at most
//! 1000 decks a game (the deck rule) — with the exact `total`.
//! Also home to the deck shapes the write tools answer with ([`DeckSummary`],
//! [`SectionSummary`]).

use std::collections::HashMap;

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use sea_orm::prelude::DateTimeUtc;
use serde::{Deserialize, Serialize};

use crate::auth::username::handle_of;
use crate::entities::deck;
use crate::error::AppError;
use crate::handlers::decks::{
    DeckDetail, DeckIssueStatus, DeckResponse, DeckRuleViolation, analyse_legality, deck_detail,
    deck_header, list_folders_for, load_analysis, load_deck, user_decks,
};

use crate::handlers::sharing::decks::public_decks_for;

use super::super::dto::{CardLine, Links, truncate_chars};
use super::super::seal::DeckSeal;
use super::deck_analysis::legality_summary;
use super::deck_sections::find_by_name;
use super::public_handle::{
    MAX_HANDLE_CHARS, PublicSurface, not_public, public_deck, public_handle,
};
use super::{
    MAX_LIST_CARDS, ToolContext, ToolFailure, check_len, check_range, input_schema, read_only,
    resolve_deck_id, resolve_folder_id, resolve_game, trimmed,
};

pub const LIST_NAME: &str = "list_decks";
pub const GET_NAME: &str = "get_deck";
/// Most decks one `list_decks` page returns (and its default `limit`).
pub const MAX_DECKS_LISTED: u8 = 100;
/// Highest `list_decks` `page` accepted (a user holds far fewer decks a game).
pub const MAX_DECK_PAGE: u32 = 1_000;
/// In the deck listings (`list_decks`, `get_public_profile`, `find_decks_with_card` — through
/// [`DeckSummary::listed`]), a deck description longer than this many characters is cut
/// (with an ellipsis); every other deck tool returns it whole.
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
    #[schemars(length(max = MAX_HANDLE_CHARS))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub handle: Option<String>,
    /// Only the decks filed in this folder (a `folder_id` from list_deck_folders). The
    /// user's own decks only: folders are private, so not with `handle`.
    #[schemars(range(min = 1))]
    #[serde(default)]
    #[schemars(with = "i64")]
    pub folder_id: Option<i64>,
    /// Decks per page (1–100, default 100).
    #[schemars(range(min = 1, max = MAX_DECKS_LISTED))]
    #[serde(default)]
    #[schemars(with = "u8")]
    pub limit: Option<u8>,
    /// Which page of `limit` decks (1-based, default 1); `has_more` says whether to ask for
    /// the next.
    #[schemars(range(min = 1, max = MAX_DECK_PAGE))]
    #[serde(default)]
    #[schemars(with = "u32")]
    pub page: Option<u32>,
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
    #[schemars(length(max = MAX_HANDLE_CHARS))]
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
    /// The whole description, except in the deck listings (list_decks, get_public_profile,
    /// find_decks_with_card), which cut it to 200 characters.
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

    /// The summary as the deck listings give it: the description cut to
    /// [`MAX_DESCRIPTION_CHARS`] (with an ellipsis) — one rule for `list_decks` (up to 100
    /// decks a page), `get_public_profile` (up to 25) and `find_decks_with_card` (up to 100).
    pub fn listed(mut self) -> Self {
        self.description = self
            .description
            .map(|d| truncate_chars(&d, MAX_DESCRIPTION_CHARS));
        self
    }

    /// The summary as a deck listing shows it to this call ([`listed`](Self::listed)) — or,
    /// for a deck in play against the caller's assistant ([`DeckSeal`]), its header only. The
    /// one way a listing (`list_decks`, `get_public_profile`, `find_decks_with_card`, the
    /// resources list) shapes a deck row.
    pub fn listed_for(self, seal: &DeckSeal) -> ListedDeck {
        match seal.get(self.deck_id) {
            None => ListedDeck::Full(self.listed()),
            Some(sealed) => ListedDeck::InPlay(InPlayDeck {
                deck_id: self.deck_id,
                name: self.name,
                format: self.format,
                is_public: self.is_public,
                updated_at: self.updated_at,
                url: self.url,
                folder_id: self.folder_id,
                in_play: true,
                room_code: sealed.room_code.clone(),
            }),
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

/// One deck row of a listing: the whole summary, or only the header of a deck in play
/// against your assistant seat ([`DeckSummary::listed_for`]).
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum ListedDeck {
    Full(DeckSummary),
    InPlay(InPlayDeck),
}

impl ListedDeck {
    pub fn deck_id(&self) -> i32 {
        match self {
            Self::Full(deck) => deck.deck_id,
            Self::InPlay(deck) => deck.deck_id,
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Self::Full(deck) => &deck.name,
            Self::InPlay(deck) => &deck.name,
        }
    }

    pub fn format(&self) -> Option<&str> {
        match self {
            Self::Full(deck) => deck.format.as_deref(),
            Self::InPlay(deck) => deck.format.as_deref(),
        }
    }
}

/// A deck in play against your assistant seat at the online table (`mcp::seal`): its header
/// only — no card count, colours, commanders, value or description — until that game ends.
#[derive(Debug, Serialize)]
pub struct InPlayDeck {
    pub deck_id: i32,
    pub name: String,
    pub format: Option<String>,
    pub is_public: bool,
    pub updated_at: DateTimeUtc,
    pub url: String,
    pub folder_id: Option<i32>,
    /// Always true: this deck is in play against you at the play table `room_code`, so its
    /// contents can't be read through this connection until that game ends (or the table is
    /// closed).
    pub in_play: bool,
    pub room_code: String,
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
    /// This page, most recently updated first (a deck in play against you: its header only,
    /// with `in_play: true`).
    pub decks: Vec<ListedDeck>,
    pub page: u32,
    /// How many decks match in all (the query, the folder).
    pub total: usize,
    /// Whether a later page has more.
    pub has_more: bool,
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
        "List the user's decks, most recently updated first, a page at a time (`limit` \
         1–100, default 100; `page`): name, format, card count, colours, commanders, value \
         and the description (cut to 200 characters; get_deck returns it whole). `total` is \
         the exact number of matching decks and `has_more` says whether to ask for the next \
         page. `query` keeps only the decks whose name contains every one of its words; \
         `folder_id` (from list_deck_folders) only the decks filed in that folder. Use a \
         deck's `deck_id` with get_deck and the deck write tools. A deck's `folder_id` is \
         the folder it is filed under, `null` for none. With `handle` (another player's \
         public handle, e.g. \"alice-0001\") it lists that player's public decks instead — \
         read-only to you: pass the same `handle` to get_deck, `url` is the public page and \
         `folder_id` is always null (folders are private, so `folder_id` cannot go with \
         `handle`); an unknown handle and one with no public deck answer the same not-found. \
         A deck in play against you at an online play table is listed by its header only \
         (`in_play: true` and its `room_code`, no contents) until that game ends.",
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
    let folder_id = input.folder_id.map(resolve_folder_id).transpose()?;
    if folder_id.is_some() && handle.is_some() {
        return Err(ToolFailure::new(
            "folder_id lists the user's own decks (folders are private); omit it with handle",
        ));
    }
    let limit = usize::from(check_range(
        "limit",
        input.limit.unwrap_or(MAX_DECKS_LISTED),
        MAX_DECKS_LISTED,
    )?);
    let page = check_range("page", input.page.unwrap_or(1), MAX_DECK_PAGE)?;
    if let Some(folder_id) = folder_id {
        // The folder tools' own not-found: a folder that is not the caller's (or this
        // game's) is unknown, never an empty folder.
        let folders = list_folders_for(ctx.state, ctx.principal.user.id, &game).await?;
        if !folders.iter().any(|folder| folder.id == folder_id) {
            return Err(AppError::NotFound("folder not found".to_string()).into());
        }
    }
    let decks: Vec<DeckResponse> = match handle {
        None => user_decks(ctx.state, ctx.principal.user.id, &game, query)
            .await?
            .into_iter()
            .filter(|deck| folder_id.is_none_or(|id| deck.folder_id == Some(id)))
            .collect(),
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
    let total = decks.len();
    let (skip, has_more) = page_window(total, page, limit);
    Ok(ListDecksOutput {
        decks: decks
            .into_iter()
            .skip(skip)
            .take(limit)
            .map(|deck| {
                let summary = DeckSummary::new(ctx.links, deck);
                match handle {
                    Some(handle) => summary.public(ctx.links, handle),
                    None => summary,
                }
                .listed_for(&ctx.seal)
            })
            .collect(),
        page,
        total,
        has_more,
    })
}

/// Where page `page` of `limit` rows starts in a list of `total`, and whether a later page
/// has more: `(skip, has_more)`.
fn page_window(total: usize, page: u32, limit: usize) -> (usize, bool) {
    let skip = (page as usize - 1).saturating_mul(limit);
    (skip, skip.saturating_add(limit) < total)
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
            let (owner, deck) = public_deck(ctx, handle, deck_id, &game).await?;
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
    .map(legality_summary);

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

    #[test]
    fn a_page_window_walks_the_list_to_its_end() {
        assert_eq!(page_window(250, 1, 100), (0, true));
        assert_eq!(page_window(250, 2, 100), (100, true));
        assert_eq!(page_window(250, 3, 100), (200, false));
        assert_eq!(page_window(250, 4, 100), (300, false));
        assert_eq!(page_window(100, 1, 100), (0, false));
        assert_eq!(page_window(0, 1, 100), (0, false));
        assert!(!page_window(5, MAX_DECK_PAGE, 100).1);
    }

    #[test]
    fn a_listed_summary_cuts_its_description_to_200_characters() {
        let links = Links::new("https://cards.example");
        let deck = |description: Option<String>| DeckSummary {
            deck_id: 1,
            name: "Deck".to_string(),
            format: None,
            description,
            card_count: 0,
            color_identity: None,
            commanders: Vec::new(),
            value_usd: None,
            is_public: false,
            updated_at: DateTimeUtc::default(),
            url: links.deck_page("mtg", 1),
            folder_id: None,
        };
        let cut = deck(Some("é".repeat(4000))).listed().description.unwrap();
        assert_eq!(cut.chars().count(), MAX_DESCRIPTION_CHARS);
        assert!(cut.ends_with('…'));
        let short = "short".to_string();
        assert_eq!(deck(Some(short.clone())).listed().description, Some(short));
        assert_eq!(deck(None).listed().description, None);
    }
}
