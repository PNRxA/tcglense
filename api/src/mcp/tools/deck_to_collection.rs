//! `add_deck_to_collection`: every card of one of the user's decks (the deck proper plus its
//! sideboard — maybeboards skipped) or of a published precon (every board) into the user's
//! card collection, through the REST "add to collection" cores
//! ([`add_deck_cards_to_collection_with`] after [`load_deck`],
//! [`add_precon_cards_to_collection_with`]) — i.e. `collection_import::merge_holdings`: additive, **not** idempotent. With a `handle`,
//! the deck is another user's **public** deck, resolved as the REST public route
//! (`add_public_deck_to_collection`) resolves it — `load_public_deck`, an unknown handle and a
//! private deck one "deck not found" — then the same [`add_deck_cards_to_collection_with`]
//! core, into the caller's collection (the owner's is never touched).
//!
//! A write tool: `server.rs`'s dispatch refuses it for a read-only credential before `run` is
//! reached (so such a call spends no rate budget either). On REST the same work is the
//! `Import` per-user class (classified by path in `ratelimit/per_user.rs`); `/api/mcp` is one
//! General path, so `run` charges that class itself ([`rate::COLLECTION_ADD`]), against the
//! very bucket the REST routes drain.
//!
//! With `preview: true` ([`super::preview`]) the same cores run with
//! [`Apply::Preview`]: the import engine's `merge` stops before its plan is applied (the
//! existing-star fold it plans against runs in a transaction of the engine's own, rolled
//! back), and nothing is bumped — the answer is what the real call would add, marked `preview: true`. A preview
//! still charges the `Import` class: it does the same reads and planning.

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::collection_import::Apply;
use crate::handlers::decks::{
    CollectionAddSummary, add_deck_cards_to_collection_with, deck_header, load_deck,
};
use crate::handlers::precons::{add_precon_cards_to_collection_with, load_precon};

use super::deck_cards::{DeckRef, deck_ref};
use super::deck_copy::load_public_source;
use super::precons::MAX_SLUG_CHARS;
use super::public_handle::{MAX_HANDLE_CHARS, public_handle};
use super::{
    COLLECTION_ADD_CONFIRMATION, ToolContext, ToolFailure, check_len, input_schema, preview, rate,
    resolve_deck_id, resolve_game, trimmed, write,
};

pub const NAME: &str = "add_deck_to_collection";

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct AddDeckToCollectionInput {
    /// One of the user's decks (a `deck_id` from list_decks) — or, with `handle`, the id of
    /// that user's public deck. Give exactly one of `deck_id` and `precon`.
    #[schemars(range(min = 1))]
    #[serde(default)]
    #[schemars(with = "i64")]
    pub deck_id: Option<i64>,
    /// Another user's public handle (e.g. "alice-0001"), to add their public deck `deck_id`
    /// to the user's own collection. Only with `deck_id`.
    #[schemars(length(max = MAX_HANDLE_CHARS))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub handle: Option<String>,
    /// A published precon's `slug` (from search_precons). Give exactly one of `deck_id` and
    /// `precon`.
    #[schemars(length(min = 1, max = MAX_SLUG_CHARS))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub precon: Option<String>,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
    /// true to preview: nothing is written, and the answer is what the call would return, marked `preview: true`. Default false.
    #[serde(default)]
    #[schemars(with = "bool")]
    pub preview: Option<bool>,
}

#[derive(Debug, Serialize)]
pub struct AddDeckToCollectionOutput {
    /// Where the cards came from.
    pub source: Source,
    /// What went into the user's card collection, on top of what they already owned.
    pub added_to_collection: Added,
    /// Present (true) only on a preview: nothing was written.
    #[serde(skip_serializing_if = "preview::is_false")]
    pub preview: bool,
}

/// The deck (as every deck tool names one) or precon whose cards were added.
#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Source {
    Deck(DeckRef),
    /// Another user's public deck.
    PublicDeck {
        deck_id: i32,
        name: String,
        /// The owner's public handle.
        handle: String,
        /// Copies in the deck (maybeboard excluded).
        card_count: i64,
        /// An absolute link to the deck's public page.
        url: String,
    },
    Precon {
        slug: String,
        name: String,
        url: String,
    },
}

/// The collection-add summary, named for an assistant: these are cards and copies of
/// cards, added to the card collection (never the wish list, never the deck).
#[derive(Debug, Serialize)]
pub struct Added {
    /// Distinct cards (printings) whose collection counts went up.
    pub distinct_cards: usize,
    /// Regular (non-foil) copies added.
    pub regular_copies: i64,
    /// Foil copies added.
    pub foil_copies: i64,
    /// `regular_copies + foil_copies`.
    pub total_copies: i64,
    /// Distinct cards of the source that were NOT added because they are no longer in the
    /// catalog (normally 0).
    pub skipped_cards: usize,
}

impl From<CollectionAddSummary> for Added {
    fn from(summary: CollectionAddSummary) -> Self {
        Self {
            distinct_cards: summary.cards,
            regular_copies: summary.regular_copies,
            foil_copies: summary.foil_copies,
            total_copies: summary.regular_copies + summary.foil_copies,
            skipped_cards: summary.skipped_cards,
        }
    }
}

pub fn tool() -> Tool {
    Tool::new(
        NAME,
        format!(
            "Add every card of one of the user's decks (`deck_id`; its maybeboards don't \
             count, its sideboard does) or of a published precon (`precon`, a slug from \
             search_precons) to the user's card collection — give exactly one. With `handle`, \
             `deck_id` is that user's public deck (its maybeboards don't count either), added \
             to this user's collection; a private deck or unknown handle is \"deck not \
             found\". Additive and \
             NOT idempotent: the counts go up by the deck's, so calling it twice adds \
             everything twice. It does not touch the wish list or the deck. {} Returns the \
             source and how many distinct cards and regular / foil copies were added; \
             `preview: true` answers the same without adding anything. \
             {COLLECTION_ADD_CONFIRMATION}",
            rate::COLLECTION_ADD.sentence()
        ),
        input_schema::<AddDeckToCollectionInput>(),
    )
    .with_title("Add deck to collection")
    .with_annotations(write("Add deck to collection", false))
}

/// What a valid call names, after the argument-shape checks.
#[derive(Debug, PartialEq, Eq)]
enum Target<'a> {
    Deck(i32),
    PublicDeck(i32, &'a str),
    Precon(&'a str),
}

/// Exactly one of `deck_id` / `precon`, range- and length-checked, and `handle` only beside a
/// `deck_id` — no DB work. A blank `precon` or `handle` counts as absent (some clients send
/// `""` for an unfilled optional).
fn target(input: &AddDeckToCollectionInput) -> Result<Target<'_>, ToolFailure> {
    let handle = public_handle(input.handle.as_deref())?;
    if handle.is_some() && input.deck_id.is_none() {
        return Err(ToolFailure::new(
            "handle names whose public deck to add: give it with that deck's deck_id",
        ));
    }
    match (input.deck_id, trimmed(input.precon.as_deref())) {
        (Some(_), Some(_)) | (None, None) => Err(ToolFailure::new(
            "give exactly one of deck_id (one of the user's decks) or precon (a precon slug)",
        )),
        (Some(deck_id), None) => {
            let deck_id = resolve_deck_id(deck_id)?;
            Ok(match handle {
                Some(handle) => Target::PublicDeck(deck_id, handle),
                None => Target::Deck(deck_id),
            })
        }
        // As `create_deck`'s `from_precon`: trimmed, capped at the precon slug length.
        (None, Some(slug)) => {
            check_len("precon", slug, MAX_SLUG_CHARS)?;
            Ok(Target::Precon(slug))
        }
    }
}

pub async fn run(
    ctx: &ToolContext<'_>,
    input: AddDeckToCollectionInput,
) -> Result<AddDeckToCollectionOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let target = target(&input)?;
    let user_id = ctx.principal.user.id;
    let is_preview = preview::requested(input.preview);
    let apply = if is_preview {
        Apply::Preview
    } else {
        Apply::Write
    };

    // The `Import` charge — REST's by-path classification, restated. It sits after the cheap
    // argument-shape checks above (a malformed call never reaches REST's handler either, and
    // costs nothing here) and before any DB work or write: the deck/precon lookup included,
    // so a refused call reads nothing and writes nothing.
    rate::COLLECTION_ADD.charge(ctx, NAME).await?;

    let (source, summary) = match target {
        Target::Deck(deck_id) => {
            // Someone else's or an unknown deck is the one "deck not found".
            let deck = load_deck(ctx.state, user_id, &game, deck_id).await?;
            // Every read before the write: the merge is not idempotent, so a read failing
            // after it would report an error for cards already added, and a retry would add
            // them twice. The deck itself is never changed, so the header is the same either way.
            let source = Source::Deck(deck_ref(ctx, &deck).await?);
            let summary =
                add_deck_cards_to_collection_with(ctx.state, user_id, &deck, apply).await?;
            (source, summary)
        }
        Target::PublicDeck(deck_id, handle) => {
            // The REST public route's resolver: an unknown handle, a private deck and another
            // game's deck are the one "deck not found".
            let (handle, deck) = load_public_source(ctx, handle, deck_id, &game).await?;
            // Every read before the write, as for the user's own deck.
            let header = deck_header(&ctx.state.db, &deck).await?;
            let source = Source::PublicDeck {
                deck_id: deck.id,
                name: deck.name.clone(),
                url: ctx.links.public_deck_page(&handle, deck.id),
                handle,
                card_count: header.card_count,
            };
            // The caller's collection — the owner's is never touched.
            let summary =
                add_deck_cards_to_collection_with(ctx.state, user_id, &deck, apply).await?;
            (source, summary)
        }
        Target::Precon(slug) => {
            // Read for the answer's name (the core loads it again; an unknown slug is its
            // own "preconstructed deck not found" either way).
            let precon = load_precon(ctx.state, &game, slug).await?;
            let summary =
                add_precon_cards_to_collection_with(ctx.state, user_id, &game, slug, apply).await?;
            let source = Source::Precon {
                url: ctx.links.precon_page(&game, &precon.slug),
                slug: precon.slug,
                name: precon.name,
            };
            (source, summary)
        }
    };
    Ok(AddDeckToCollectionOutput {
        source,
        added_to_collection: summary.into(),
        preview: is_preview,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(deck_id: Option<i64>, precon: Option<&str>) -> AddDeckToCollectionInput {
        AddDeckToCollectionInput {
            deck_id,
            handle: None,
            precon: precon.map(str::to_string),
            game: None,
            preview: None,
        }
    }

    fn public(
        deck_id: Option<i64>,
        handle: &str,
        precon: Option<&str>,
    ) -> AddDeckToCollectionInput {
        AddDeckToCollectionInput {
            handle: Some(handle.to_string()),
            ..input(deck_id, precon)
        }
    }

    #[test]
    fn a_handle_names_a_public_deck_and_only_beside_a_deck_id() {
        assert_eq!(
            target(&public(Some(3), " alice-0001 ", None)).ok(),
            Some(Target::PublicDeck(3, "alice-0001"))
        );
        // A blank handle is absent: the user's own deck.
        assert_eq!(
            target(&public(Some(3), "  ", None)).ok(),
            Some(Target::Deck(3))
        );
        for bad in [
            public(None, "alice-0001", None),
            public(None, "alice-0001", Some("some-slug")),
            public(Some(3), "alice-0001", Some("some-slug")),
            public(Some(0), "alice-0001", None),
            public(Some(3), &"h".repeat(MAX_HANDLE_CHARS + 1), None),
        ] {
            assert!(target(&bad).is_err(), "{bad:?}");
        }
        let alone = target(&public(None, "alice-0001", None)).unwrap_err().0;
        assert!(alone.contains("with that deck's deck_id"), "{alone}");
    }

    #[test]
    fn exactly_one_source_is_named_and_checked() {
        assert_eq!(target(&input(Some(3), None)).ok(), Some(Target::Deck(3)));
        assert_eq!(
            target(&input(None, Some("  some-slug "))).ok(),
            Some(Target::Precon("some-slug"))
        );
        // A blank precon is absent, so beside a deck_id it is the deck.
        for blank in ["", "   "] {
            assert_eq!(
                target(&input(Some(3), Some(blank))).ok(),
                Some(Target::Deck(3))
            );
        }
        for bad in [
            input(Some(3), Some("some-slug")),
            input(None, None),
            input(Some(0), None),
            input(Some(i64::from(i32::MAX) + 1), None),
            input(None, Some("   ")),
            input(None, Some(&"x".repeat(MAX_SLUG_CHARS + 1))),
        ] {
            assert!(target(&bad).is_err(), "{bad:?}");
        }
        // A blank precon alone is "neither given", not "precon must not be empty".
        let neither = target(&input(None, Some("  "))).unwrap_err().0;
        assert!(neither.starts_with("give exactly one"), "{neither}");
    }
}
