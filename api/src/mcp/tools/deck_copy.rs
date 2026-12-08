//! `copy_deck`: duplicate a deck into the user's decks — one of their own (`deck_id`, after
//! [`load_deck`], the REST duplicate) or another user's **public** deck (`deck_id` +
//! `handle`, after [`load_public_deck`], the REST public copy) — through the one core both
//! REST routes share ([`copy_deck_into_decks`]), which writes through
//! `decks::copy::insert_deck_with_cards` (the deck cap, one transaction).
//!
//! A write tool: `server.rs`'s dispatch refuses it for a read-only credential before `run` is
//! reached. Both REST copy routes are the General per-user class (`ratelimit/per_user.rs`),
//! so the tool charges nothing beyond `/api/mcp`'s own General bucket. A deck that is not the
//! caller's, an unknown handle, a private deck and another game's public deck are all the one
//! `"deck not found"` — never an existence oracle.

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::auth::username::{MAX_USERNAME_LEN, handle_of};
use crate::error::AppError;
use crate::handlers::decks::{MAX_DECK_NAME, copy_deck_into_decks, deck_detail, load_deck};
use crate::handlers::sharing::decks::load_public_deck;

use super::decks::{DeckSummary, SectionSummary, section_summaries};
use super::{
    ToolContext, ToolFailure, check_len, input_schema, resolve_deck_id, resolve_game, trimmed,
    write,
};

pub const NAME: &str = "copy_deck";

/// Longest `handle` accepted, in characters: a username, `-`, and a discriminator.
pub const MAX_HANDLE_CHARS: usize = MAX_USERNAME_LEN + 12;

/// The sentence `copy_deck`'s description ends with: the user sees which deck is copied
/// (and whose, for a public one) and what the copy will be called, and confirms it first.
pub const COPY_CONFIRMATION: &str = "Only call this after showing the user which deck will \
     be copied (its name, and whose it is when it is another user's public deck) and what \
     the copy will be called, and getting their explicit confirmation.";

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct CopyDeckInput {
    /// The deck to copy: one of the user's decks (a `deck_id` from list_decks), or — with
    /// `handle` — the id of that user's public deck.
    #[schemars(range(min = 1))]
    pub deck_id: i64,
    /// Another user's public handle (e.g. "alice-0001", as their public profile and deck
    /// links show it), to copy their public deck `deck_id`. Omit to copy one of the user's
    /// own decks.
    #[schemars(length(max = 32))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub handle: Option<String>,
    /// The copy's name (1–200 characters). Omitted = the source's name plus " (copy)".
    #[schemars(length(max = 200))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub name: Option<String>,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct CopyDeckOutput {
    /// The new deck — the user's own, private — as list_decks reports it.
    pub deck: DeckSummary,
    /// Every section of the new deck, in order.
    pub sections: Vec<SectionSummary>,
    /// The deck it was copied from.
    pub copied_from: CopiedFrom,
}

/// The source of a copy.
#[derive(Debug, Serialize)]
pub struct CopiedFrom {
    pub deck_id: i32,
    pub name: String,
    /// The owner's public handle for another user's public deck; `null` for the user's own.
    pub handle: Option<String>,
    /// An absolute link to the source deck's page (the public page for a public deck).
    pub url: String,
}

pub fn tool() -> Tool {
    Tool::new(
        NAME,
        format!(
            "Copy a deck into the user's decks: one of their own (`deck_id` from list_decks) — \
             the copy is filed in the same folder — or, with `handle`, another user's public \
             deck — the copy starts in no folder. The copy is a new private deck owned by the \
             user, named `name` or else the source's name plus \" (copy)\", with the source's \
             format, description, sections (maybeboards included) and every card with its \
             regular and foil counts; the source is not changed. Calling it twice makes two \
             copies. A user has at most 1000 decks per game. A deck that is not the user's, a \
             private deck and an unknown handle are all \"deck not found\". Returns the new \
             deck (its `deck_id` for the other deck tools), its sections and the source. \
             {COPY_CONFIRMATION}"
        ),
        input_schema::<CopyDeckInput>(),
    )
    .with_title("Copy deck")
    .with_annotations(write("Copy deck", false))
}

/// The SPA's public deck page, `/u/{handle}/decks/{deck_id}` (`web/src/router/index.ts`),
/// as an absolute link off `PUBLIC_SITE_URL`. `handle` is a resolved owner's own
/// (`handle_of`: `[A-Za-z0-9_]` and one `-`), so it needs no escaping.
pub fn public_deck_url(ctx: &ToolContext<'_>, handle: &str, deck_id: i32) -> String {
    format!(
        "{}/u/{handle}/decks/{deck_id}",
        ctx.state.config.public_site_url.trim_end_matches('/')
    )
}

/// The other user's public deck `deck_id` under `handle`, through the public routes' own
/// resolver (an unknown handle and a private deck are one "deck not found"), held to `game`
/// (the deck tools are per game, so another game's public deck is that same answer), with
/// the owner's handle as their profile spells it. Shared with `add_deck_to_collection`.
pub async fn load_public_source(
    ctx: &ToolContext<'_>,
    handle: &str,
    deck_id: i32,
    game: &str,
) -> Result<(String, crate::entities::deck::Model), ToolFailure> {
    let (owner, deck) = load_public_deck(ctx.state, handle, deck_id).await?;
    if deck.game != game {
        return Err(AppError::NotFound("deck not found".to_string()).into());
    }
    let handle = handle_of(&owner).unwrap_or_else(|| handle.to_string());
    Ok((handle, deck))
}

/// The validated arguments: the source and the copy's name — no DB work.
#[derive(Debug, PartialEq, Eq)]
struct Plan<'a> {
    deck_id: i32,
    handle: Option<&'a str>,
    name: Option<&'a str>,
}

fn plan(input: &CopyDeckInput) -> Result<Plan<'_>, ToolFailure> {
    let deck_id = resolve_deck_id(input.deck_id)?;
    let handle = trimmed(input.handle.as_deref());
    if let Some(handle) = handle {
        check_len("handle", handle, MAX_HANDLE_CHARS)?;
    }
    // A name the caller gives is held to the deck-name rule; blank is refused rather than
    // silently falling back to the default (the user asked for a name).
    let name = match input.name.as_deref() {
        Some(name) => {
            let name =
                trimmed(Some(name)).ok_or_else(|| ToolFailure::new("name must not be blank"))?;
            check_len("name", name, MAX_DECK_NAME)?;
            Some(name)
        }
        None => None,
    };
    Ok(Plan {
        deck_id,
        handle,
        name,
    })
}

pub async fn run(
    ctx: &ToolContext<'_>,
    input: CopyDeckInput,
) -> Result<CopyDeckOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let plan = plan(&input)?;
    let user_id = ctx.principal.user.id;

    let (source, folder_id, copied_from) = match plan.handle {
        None => {
            // Someone else's or an unknown deck is the one "deck not found".
            let source = load_deck(ctx.state, user_id, &game, plan.deck_id).await?;
            let copied_from = CopiedFrom {
                deck_id: source.id,
                name: source.name.clone(),
                handle: None,
                url: ctx.links.deck_page(&game, source.id),
            };
            // The user's own folder: the copy lands beside its source, as on REST.
            let folder_id = source.folder_id;
            (source, folder_id, copied_from)
        }
        Some(handle) => {
            let (handle, source) = load_public_source(ctx, handle, plan.deck_id, &game).await?;
            let copied_from = CopiedFrom {
                deck_id: source.id,
                name: source.name.clone(),
                url: public_deck_url(ctx, &handle, source.id),
                handle: Some(handle),
            };
            // Someone else's folders mean nothing to the user: the copy starts loose.
            (source, None, copied_from)
        }
    };

    let copy = copy_deck_into_decks(
        ctx.state,
        user_id,
        &source,
        folder_id,
        plan.name.map(str::to_string),
    )
    .await?;
    let detail = deck_detail(ctx.state, &copy, handle_of(&ctx.principal.user)).await?;
    Ok(CopyDeckOutput {
        deck: DeckSummary::of(ctx, &copy).await?,
        sections: section_summaries(&detail),
        copied_from,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(deck_id: i64, handle: Option<&str>, name: Option<&str>) -> CopyDeckInput {
        CopyDeckInput {
            deck_id,
            handle: handle.map(str::to_string),
            name: name.map(str::to_string),
            game: None,
        }
    }

    #[test]
    fn the_source_and_name_are_checked_before_anything_runs() {
        assert_eq!(
            plan(&input(3, None, None)).ok(),
            Some(Plan {
                deck_id: 3,
                handle: None,
                name: None,
            })
        );
        assert_eq!(
            plan(&input(3, Some(" alice-0001 "), Some("  v2 "))).ok(),
            Some(Plan {
                deck_id: 3,
                handle: Some("alice-0001"),
                name: Some("v2"),
            })
        );
        // A blank handle is absent: the user's own deck.
        assert_eq!(
            plan(&input(3, Some("  "), None)).ok().map(|p| p.handle),
            Some(None)
        );
        for bad in [
            input(0, None, None),
            input(i64::from(i32::MAX) + 1, None, None),
            input(3, Some(&"h".repeat(MAX_HANDLE_CHARS + 1)), None),
            input(3, None, Some("   ")),
            input(3, None, Some(&"n".repeat(MAX_DECK_NAME + 1))),
        ] {
            assert!(plan(&bad).is_err(), "{bad:?}");
        }
        assert!(plan(&input(3, None, Some(&"é".repeat(MAX_DECK_NAME)))).is_ok());
    }

    #[test]
    fn the_confirmation_names_the_source_and_the_copy() {
        assert!(COPY_CONFIRMATION.contains("explicit confirmation"));
        assert!(COPY_CONFIRMATION.contains("which deck will be copied"));
        assert!(COPY_CONFIRMATION.contains("what the copy will be called"));
        assert!(
            tool()
                .description
                .unwrap_or_default()
                .ends_with(COPY_CONFIRMATION)
        );
    }
}
