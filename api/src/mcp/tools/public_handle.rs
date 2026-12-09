//! The `handle` argument every handle-addressed read and copy shares — the MCP twin of the
//! REST `/api/u/{handle}/…` routes — and the one answer each public surface gives when a
//! handle shares nothing there.
//!
//! * [`public_handle`] validates the argument (trimmed, blank = absent, at most
//!   [`MAX_HANDLE_CHARS`]) for every tool that takes one: `get_holdings`, `list_holdings`,
//!   `get_holdings_analysis`, `list_product_holdings`, `list_decks`, `get_deck`,
//!   `get_deck_analysis`, `copy_deck`, `add_deck_to_collection` and `get_public_profile`.
//! * A list or profile surface (collection, wish list, sealed products on either, the deck
//!   list, the profile) answers [`not_public`]: one message per [`PublicSurface`], whichever
//!   tool reads it, so `list_holdings` and `list_product_holdings` on the same list read alike.
//! * A single public deck answers the deck tools' one `"deck not found"` ([`public_deck`]),
//!   another game's public deck included — the documented deck invariant (foreign/unknown =
//!   one not-found).
//!
//! Private and unknown are indistinguishable everywhere (`docs/invariants.md` § "Collection
//! & wish list", § "Decks"): the REST cores already answer an unknown handle, a malformed
//! one and a handle that shares nothing with the same `404`, and these helpers turn that into
//! one message, so a tool result never says which of them it was.

use crate::auth::username::{MAX_DISCRIMINATOR, MAX_USERNAME_LEN};
use crate::entities::{deck, user};
use crate::error::AppError;
use crate::handlers::sharing::decks::load_public_deck;
use crate::handlers::sharing::{require_public_handle, require_public_wishlist_handle};

use super::adjust::HoldingList;
use super::{ToolContext, ToolFailure, check_len, trimmed};

/// Decimal digits in `n` (`n >= 0`).
const fn digits(mut n: i32) -> usize {
    let mut count = 1;
    while n >= 10 {
        n /= 10;
        count += 1;
    }
    count
}

/// Longest `handle` accepted, in characters: the longest handle the app can issue —
/// `auth::username::format_handle`'s `{username}-{discriminator:04}` with a username at the
/// username rule's [`MAX_USERNAME_LEN`] (20) and a discriminator up to [`MAX_DISCRIMINATOR`]
/// (9999, four digits) — so 25. A longer one cannot name anyone.
pub const MAX_HANDLE_CHARS: usize = MAX_USERNAME_LEN + 1 + digits(MAX_DISCRIMINATOR);

/// What a single public deck read answers for a deck that is not there to read: unknown
/// handle, private, absent or another game's (the public deck core's own `404` body).
pub const DECK_NOT_FOUND: &str = "deck not found";

/// What a handle-addressed list or profile read can find nothing public in — each surface's
/// one not-found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PublicSurface {
    Profile,
    /// The card collection and the sealed products on it.
    Collection,
    /// The wish list's cards and the sealed products on it.
    Wishlist,
    /// The public deck list.
    Decks,
}

impl From<HoldingList> for PublicSurface {
    fn from(list: HoldingList) -> Self {
        match list {
            HoldingList::Collection => Self::Collection,
            HoldingList::Wishlist => Self::Wishlist,
        }
    }
}

/// The optional `handle` argument, trimmed (blank counts as absent) and bounded.
pub fn public_handle(handle: Option<&str>) -> Result<Option<&str>, ToolFailure> {
    let handle = trimmed(handle);
    if let Some(handle) = handle {
        check_len("handle", handle, MAX_HANDLE_CHARS)?;
    }
    Ok(handle)
}

/// A public core's failure as the tool reports it: its `404` — an unknown or malformed
/// handle, or one that shares nothing there, which the core never tells apart — becomes the
/// surface's one message; any other error passes through.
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

/// The owner of the public `list` (collection or wish list) at `handle`, through the public
/// routes' own visibility gate (`require_public_handle` / `require_public_wishlist_handle`),
/// each gated on that list's own flag. An unknown handle and a list that is not public are
/// [`not_public`]'s one message for the list.
pub async fn public_list_owner(
    ctx: &ToolContext<'_>,
    list: HoldingList,
    handle: &str,
    game: &str,
) -> Result<i32, ToolFailure> {
    let owner = match list {
        HoldingList::Collection => require_public_handle(ctx.state, handle, game).await,
        HoldingList::Wishlist => require_public_wishlist_handle(ctx.state, handle, game).await,
    };
    owner.map_err(not_public(handle, game, list.into()))
}

/// Another user's public deck `deck_id` under `handle`, with its owner, through the public
/// deck routes' own resolver (`load_public_deck`: an unknown handle and a private or absent
/// deck are one [`DECK_NOT_FOUND`]) and held to `game` — the deck tools are per game, so
/// another game's public deck is that same answer. The one check `get_deck`,
/// `get_deck_analysis`, `copy_deck` and `add_deck_to_collection` share.
pub async fn public_deck(
    ctx: &ToolContext<'_>,
    handle: &str,
    deck_id: i32,
    game: &str,
) -> Result<(user::Model, deck::Model), ToolFailure> {
    let (owner, deck) = load_public_deck(ctx.state, handle, deck_id).await?;
    if deck.game != game {
        return Err(ToolFailure::new(DECK_NOT_FOUND));
    }
    Ok((owner, deck))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::username::format_handle;

    #[test]
    fn the_cap_is_the_longest_handle_the_app_issues() {
        assert_eq!(MAX_HANDLE_CHARS, 25);
        let longest = format_handle(&"a".repeat(MAX_USERNAME_LEN), MAX_DISCRIMINATOR);
        assert_eq!(longest.chars().count(), MAX_HANDLE_CHARS);
        assert_eq!(digits(0), 1);
        assert_eq!(digits(9), 1);
        assert_eq!(digits(10), 2);
        assert_eq!(digits(9999), 4);
    }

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
        let failure = public_handle(Some(&format!("{longest}1"))).expect_err("too long");
        assert_eq!(failure.0, "handle must be at most 25 characters");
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

    #[test]
    fn a_holding_list_is_its_own_surface() {
        assert_eq!(
            PublicSurface::from(HoldingList::Collection),
            PublicSurface::Collection
        );
        assert_eq!(
            PublicSurface::from(HoldingList::Wishlist),
            PublicSurface::Wishlist
        );
    }
}
