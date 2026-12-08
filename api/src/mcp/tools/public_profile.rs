//! `get_public_profile`: another player's public profile — what they share and where — read
//! through the public sharing surface's own cores
//! ([`crate::handlers::sharing::public::public_profile_for`], the `GET /api/u/{handle}`
//! read, and [`crate::handlers::sharing::decks::public_decks_for`], `GET
//! /api/u/{handle}/decks`). Also home to the `handle` argument every handle-addressed read
//! shares ([`public_handle`]) and the one not-found those reads answer
//! ([`not_public`]).
//!
//! Private and unknown are indistinguishable (`docs/invariants.md` § "Collection & wish
//! list"): the REST cores already answer an unknown handle and a handle that shares nothing
//! with the same `404`, and [`not_public`] turns that into one message per surface, so a tool
//! result never says which of the two it was.

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use sea_orm::prelude::DateTimeUtc;
use serde::{Deserialize, Serialize};

use crate::auth::username::MAX_USERNAME_LEN;
use crate::error::AppError;
use crate::handlers::sharing::PublicGameSummary;
use crate::handlers::sharing::decks::public_decks_for;
use crate::handlers::sharing::public::public_profile_for;

use super::super::dto::{Links, truncate_chars};
use super::decks::{DeckSummary, MAX_DESCRIPTION_CHARS};
use super::{ToolContext, ToolFailure, check_len, input_schema, read_only, resolve_game, trimmed};

pub const NAME: &str = "get_public_profile";
/// Longest `handle` accepted, in characters: a username (at most 20) plus `-` and the
/// four-digit discriminator. A longer one cannot name anyone.
pub const MAX_HANDLE_CHARS: usize = MAX_USERNAME_LEN + 5;
/// Most public decks `get_public_profile` lists; `list_decks` with the `handle` lists up
/// to 100.
pub const MAX_PROFILE_DECKS: usize = 25;

/// What a handle-addressed read can find nothing public in — each surface's one not-found.
#[derive(Debug, Clone, Copy)]
pub enum PublicSurface {
    Profile,
    Collection,
    Wishlist,
    Decks,
}

/// The optional `handle` argument, trimmed (blank counts as absent) and bounded.
pub fn public_handle(handle: Option<&str>) -> Result<Option<&str>, ToolFailure> {
    let handle = trimmed(handle);
    if let Some(handle) = handle {
        check_len("handle", handle, MAX_HANDLE_CHARS)?;
    }
    Ok(handle)
}

/// A public core's failure as the tool reports it: its `404` — an unknown handle or one
/// that shares nothing there, which the core never tells apart — becomes the surface's one
/// message; any other error passes through.
pub fn not_public(
    handle: &str,
    game: &str,
    surface: PublicSurface,
) -> impl Fn(AppError) -> ToolFailure {
    let message = match surface {
        PublicSurface::Profile => format!(
            "no public profile found for '{handle}' (the handle is unknown, or its owner \
             shares nothing)"
        ),
        PublicSurface::Collection => format!(
            "no public collection found for '{handle}' in {game} (the handle is unknown, or \
             its owner does not share their collection)"
        ),
        PublicSurface::Wishlist => format!(
            "no public wish list found for '{handle}' in {game} (the handle is unknown, or \
             its owner does not share their wish list)"
        ),
        PublicSurface::Decks => format!(
            "no public decks found for '{handle}' (the handle is unknown, or its owner \
             shares no deck)"
        ),
    };
    move |error| match error {
        AppError::NotFound(_) => ToolFailure::new(message.clone()),
        other => ToolFailure::from(other),
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct GetPublicProfileInput {
    /// The player's public handle — their username, a dash and four digits, e.g.
    /// "alice-0001" (the handle in a TCGLense /u/… link).
    #[schemars(length(min = 1, max = 25))]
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
         contents, pass the same `handle` to list_decks / get_deck (decks) and \
         list_product_holdings (sealed products). get_sharing reads what the user themself \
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_handle_is_trimmed_and_bounded() {
        assert_eq!(public_handle(None).ok(), Some(None));
        assert_eq!(public_handle(Some("   ")).ok(), Some(None));
        assert_eq!(
            public_handle(Some(" alice-0001 ")).ok(),
            Some(Some("alice-0001"))
        );
        let longest = format!("{}-0001", "a".repeat(MAX_USERNAME_LEN));
        assert_eq!(longest.chars().count(), MAX_HANDLE_CHARS);
        assert!(public_handle(Some(&longest)).is_ok());
        assert!(public_handle(Some(&format!("{longest}1"))).is_err());
    }

    #[test]
    fn not_public_is_one_message_per_surface_and_passes_other_errors() {
        let map = not_public("bob-0002", "mtg", PublicSurface::Collection);
        // The core's unknown-handle and not-shared 404s read the same.
        let unknown = map(AppError::NotFound("collection not found".into()));
        let private = map(AppError::NotFound("something else".into()));
        assert_eq!(unknown.0, private.0);
        assert!(unknown.0.contains("bob-0002"), "{}", unknown.0);
        assert!(unknown.0.contains("the handle is unknown"), "{}", unknown.0);
        let other = map(AppError::BadRequest("nope".into()));
        assert!(!other.0.contains("bob-0002"));
        for surface in [
            PublicSurface::Profile,
            PublicSurface::Wishlist,
            PublicSurface::Decks,
        ] {
            let message = not_public("x-0001", "mtg", surface)(AppError::NotFound(String::new())).0;
            assert!(message.contains("the handle is unknown"), "{message}");
        }
    }
}
