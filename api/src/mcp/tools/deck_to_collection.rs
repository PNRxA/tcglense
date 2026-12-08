//! `add_deck_to_collection`: every card of one of the user's decks (the deck proper plus its
//! sideboard — maybeboards skipped) or of a published precon (every board) into the user's
//! card collection, through the REST "add to collection" cores
//! ([`add_deck_cards_to_collection`] after [`load_deck`], [`add_precon_cards_to_collection`])
//! — i.e. `collection_import::merge_holdings`: additive, **not** idempotent.
//!
//! A write tool: `server.rs`'s dispatch refuses it for a read-only credential before `run` is
//! reached (so such a call spends no rate budget either). On REST the same work is the
//! `Import` per-user class (10/min, classified by path in `ratelimit/per_user.rs`); `/api/mcp`
//! is one General path, so `run` charges [`StricterClass::Import`] itself, against the very
//! bucket the REST routes drain.

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::handlers::decks::{CollectionAddSummary, add_deck_cards_to_collection, load_deck};
use crate::handlers::precons::{add_precon_cards_to_collection, load_precon};
use crate::ratelimit::{StricterClass, charge_user_class};

use super::precons::MAX_SLUG_CHARS;
use super::{
    COLLECTION_ADD_CONFIRMATION, ToolContext, ToolFailure, check_len, input_schema,
    resolve_deck_id, resolve_game, write,
};

pub const NAME: &str = "add_deck_to_collection";

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct AddDeckToCollectionInput {
    /// One of the user's decks (a `deck_id` from list_decks). Give exactly one of `deck_id`
    /// and `precon`.
    #[schemars(range(min = 1))]
    #[serde(default)]
    #[schemars(with = "i64")]
    pub deck_id: Option<i64>,
    /// A published precon's `slug` (from search_precons). Give exactly one of `deck_id` and
    /// `precon`.
    #[schemars(length(min = 1, max = 200))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub precon: Option<String>,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct AddDeckToCollectionOutput {
    /// Where the cards came from.
    pub source: Source,
    /// What went into the user's card collection, on top of what they already owned.
    pub added_to_collection: Added,
}

/// The deck or precon whose cards were added.
#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Source {
    Deck {
        deck_id: i32,
        name: String,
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
             search_precons) to the user's card collection — give exactly one. Additive and \
             NOT idempotent: the counts go up by the deck's, so calling it twice adds \
             everything twice. It does not touch the wish list or the deck. Rate limited to \
             10 a minute, shared with imports in the app. Returns the source and how many \
             distinct cards and regular / foil copies were added. \
             {COLLECTION_ADD_CONFIRMATION}"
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
    Precon(&'a str),
}

/// Exactly one of `deck_id` / `precon`, range- and length-checked — no DB work.
fn target(input: &AddDeckToCollectionInput) -> Result<Target<'_>, ToolFailure> {
    match (input.deck_id, input.precon.as_deref()) {
        (Some(_), Some(_)) | (None, None) => Err(ToolFailure::new(
            "give exactly one of deck_id (one of the user's decks) or precon (a precon slug)",
        )),
        (Some(deck_id), None) => Ok(Target::Deck(resolve_deck_id(deck_id)?)),
        (None, Some(slug)) => {
            // As `create_deck`'s `from_precon`: trimmed, capped at the precon slug length.
            let slug = slug.trim();
            if slug.is_empty() {
                return Err(ToolFailure::new("precon must not be empty"));
            }
            check_len("precon", slug, MAX_SLUG_CHARS)?;
            Ok(Target::Precon(slug))
        }
    }
}

/// The failure a call over the `Import` budget gets: nothing was written.
fn rate_limited(retry_after: std::time::Duration) -> ToolFailure {
    let seconds = retry_after.as_secs().max(1);
    let unit = if seconds == 1 { "second" } else { "seconds" };
    ToolFailure::new(format!(
        "rate limited: adding decks to the collection is limited to 10 a minute (shared with \
         imports in the app), so nothing was added. Wait {seconds} {unit} before trying \
         again."
    ))
}

pub async fn run(
    ctx: &ToolContext<'_>,
    input: AddDeckToCollectionInput,
) -> Result<AddDeckToCollectionOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let target = target(&input)?;
    let user_id = ctx.principal.user.id;

    // The `Import` charge — REST's by-path classification, restated. It sits after the cheap
    // argument-shape checks above (a malformed call never reaches REST's handler either, and
    // costs nothing here) and before any DB work or write: the deck/precon lookup included,
    // so a refused call reads nothing and writes nothing.
    charge_user_class(ctx.state, StricterClass::Import, user_id)
        .await
        .map_err(rate_limited)?;

    let (source, summary) = match target {
        Target::Deck(deck_id) => {
            // Someone else's or an unknown deck is the one "deck not found".
            let deck = load_deck(ctx.state, user_id, &game, deck_id).await?;
            let summary = add_deck_cards_to_collection(ctx.state, user_id, &deck).await?;
            let source = Source::Deck {
                deck_id: deck.id,
                url: ctx.links.deck_page(&game, deck.id),
                name: deck.name,
            };
            (source, summary)
        }
        Target::Precon(slug) => {
            // Read for the answer's name (the core loads it again; an unknown slug is its
            // own "preconstructed deck not found" either way).
            let precon = load_precon(ctx.state, &game, slug).await?;
            let summary = add_precon_cards_to_collection(ctx.state, user_id, &game, slug).await?;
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
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(deck_id: Option<i64>, precon: Option<&str>) -> AddDeckToCollectionInput {
        AddDeckToCollectionInput {
            deck_id,
            precon: precon.map(str::to_string),
            game: None,
        }
    }

    #[test]
    fn exactly_one_source_is_named_and_checked() {
        assert_eq!(target(&input(Some(3), None)).ok(), Some(Target::Deck(3)));
        assert_eq!(
            target(&input(None, Some("  some-slug "))).ok(),
            Some(Target::Precon("some-slug"))
        );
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
    }

    #[test]
    fn a_refusal_names_the_wait_in_whole_seconds() {
        let message = rate_limited(std::time::Duration::from_millis(5_400)).0;
        assert!(message.contains("rate limited"), "{message}");
        assert!(message.contains("Wait 5 seconds"), "{message}");
        assert!(message.contains("nothing was added"), "{message}");
        let message = rate_limited(std::time::Duration::ZERO).0;
        assert!(message.contains("Wait 1 second "), "{message}");
    }
}
