//! `get_public_profile`: another player's public profile — what they share and where — read
//! through the public sharing surface's own cores
//! ([`crate::handlers::sharing::public::public_profile_for`], the `GET /api/u/{handle}`
//! read, and [`crate::handlers::sharing::decks::public_decks_for`], `GET
//! /api/u/{handle}/decks`), its `handle` argument and not-found through the shared
//! [`super::public_handle`] seam: an unknown handle, a malformed one and a player who shares
//! nothing answer the same not-found.

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use sea_orm::prelude::DateTimeUtc;
use serde::{Deserialize, Serialize};

use crate::error::AppError;
use crate::handlers::sharing::PublicGameSummary;
use crate::handlers::sharing::decks::public_decks_for;
use crate::handlers::sharing::public::public_profile_for;

use super::super::dto::{Links, truncate_chars};
use super::decks::{DeckSummary, MAX_DESCRIPTION_CHARS};
use super::public_handle::{MAX_HANDLE_CHARS, PublicSurface, not_public, public_handle};
use super::{ToolContext, ToolFailure, input_schema, read_only, resolve_game};

pub const NAME: &str = "get_public_profile";
/// Most public decks `get_public_profile` lists; `list_decks` with the `handle` lists up
/// to 100.
pub const MAX_PROFILE_DECKS: usize = 25;

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct GetPublicProfileInput {
    /// The player's public handle — their username, a dash and four digits, e.g.
    /// "alice-0001" (the handle in a TCGLense /u/… link).
    #[schemars(length(min = 1, max = MAX_HANDLE_CHARS))]
    pub handle: String,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct GetPublicProfileOutput {
    /// The canonical handle (the one the links use).
    pub handle: String,
    pub username: String,
    pub member_since: DateTimeUtc,
    /// An absolute link to the profile page.
    pub url: String,
    /// The public collection for the game (`null` when it is not shared).
    pub collection: Option<PublicListSummary>,
    /// The public wish list for the game (`null` when it is not shared).
    pub wishlist: Option<PublicListSummary>,
    /// The public decks for the game, most recently updated first (up to 25).
    pub decks: Vec<DeckSummary>,
    /// How many public decks the game has in all.
    pub deck_count: usize,
    /// Whether there were more public decks than were listed (list_decks with this handle
    /// lists up to 100).
    pub decks_truncated: bool,
}

/// A shared collection or wish list, as a whole.
#[derive(Debug, Serialize)]
pub struct PublicListSummary {
    /// Different cards on the list.
    pub unique_cards: i64,
    /// Card copies on the list, regular + foil.
    pub total_cards: i64,
    /// Estimated market value, USD, as a decimal string (`null` when nothing is priced).
    pub total_value_usd: Option<String>,
    /// An absolute link to the list's public page.
    pub url: String,
}

impl PublicListSummary {
    fn new(summary: PublicGameSummary, url: String) -> Self {
        Self {
            unique_cards: summary.summary.unique_cards,
            total_cards: summary.summary.total_cards,
            total_value_usd: summary.summary.total_value_usd,
            url,
        }
    }
}

impl DeckSummary {
    /// The summary of someone's **public** deck: its link is the public page under their
    /// handle, and its folder — the owner's private filing — is not reported.
    pub fn public(mut self, links: &Links, handle: &str) -> Self {
        self.url = links.public_deck_page(handle, self.deck_id);
        self.folder_id = None;
        self
    }
}

pub fn tool() -> Tool {
    Tool::new(
        NAME,
        "Read another player's public profile by their handle (e.g. \"alice-0001\", the \
         handle in a TCGLense /u/… link): their username, when they joined, and what they \
         share for the game — the public collection and wish list as totals (different \
         cards, card copies, value) with their page links, and the public decks (up to 25, \
         with `deck_count` in all). Only what the player made public is ever readable; an \
         unknown handle and a player who shares nothing answer the same not-found. For the \
         contents, pass the same `handle` to list_holdings (the cards of the public \
         collection or wish list), get_holdings_analysis (kinds \"summary\" and \"sets\"), \
         list_decks / get_deck (decks) and list_product_holdings (sealed products). \
         get_sharing reads what the user themself \
         shares.",
        input_schema::<GetPublicProfileInput>(),
    )
    .with_title("Get public profile")
    .with_annotations(read_only("Get public profile"))
}

pub async fn run(
    ctx: &ToolContext<'_>,
    input: GetPublicProfileInput,
) -> Result<GetPublicProfileOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let handle = public_handle(Some(&input.handle))?
        .ok_or_else(|| ToolFailure::new("handle must not be empty"))?;

    let profile = public_profile_for(ctx.state, handle)
        .await
        .map_err(not_public(handle, &game, PublicSurface::Profile))?;
    // The profile resolved, so the handle is real and shares something; no public deck is
    // simply none (the deck list's own 404 for "nothing public").
    let decks = match public_decks_for(ctx.state, handle).await {
        Ok(decks) => decks,
        Err(AppError::NotFound(_)) => Vec::new(),
        Err(other) => return Err(other.into()),
    };
    let canonical = profile.handle.clone();

    let pick = |lists: Vec<PublicGameSummary>| lists.into_iter().find(|list| list.game == game);
    let collection = pick(profile.games).map(|summary| {
        PublicListSummary::new(summary, ctx.links.public_collection_page(&canonical, &game))
    });
    let wishlist = pick(profile.wishlists).map(|summary| {
        PublicListSummary::new(summary, ctx.links.public_wishlist_page(&canonical, &game))
    });

    let decks: Vec<_> = decks.into_iter().filter(|deck| deck.game == game).collect();
    let deck_count = decks.len();
    let decks = decks
        .into_iter()
        .take(MAX_PROFILE_DECKS)
        .map(|deck| {
            let mut summary = DeckSummary::new(ctx.links, deck).public(ctx.links, &canonical);
            summary.description = summary
                .description
                .map(|d| truncate_chars(&d, MAX_DESCRIPTION_CHARS));
            summary
        })
        .collect();

    Ok(GetPublicProfileOutput {
        url: ctx.links.public_profile_page(&canonical),
        handle: canonical,
        username: profile.username,
        member_since: profile.member_since,
        collection,
        wishlist,
        decks,
        deck_count,
        decks_truncated: deck_count > MAX_PROFILE_DECKS,
    })
}
