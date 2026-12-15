//! `create_deck` / `update_deck` / `delete_deck`: the user's decks themselves, through the
//! deck page's write cores ([`crate::handlers::decks::create_deck_for`] — validation, the
//! deck cap, the default sections; [`crate::handlers::precons::copy_precon_into_decks`] for
//! `from_precon` — the REST precon copy; [`crate::handlers::decks::deck_from_opening_for`] for
//! `from_opening` — the REST save of a simulated sealed opening, whose Import class this tool
//! charges in-tool ([`rate::OPENING_DECK`]) after the shape checks and before any read;
//! [`crate::handlers::decks::update_deck_meta`];
//! [`crate::handlers::decks::delete_deck_row`]).
//!
//! All three are write tools: `server.rs`'s dispatch refuses them for a read-only credential
//! before `run` is reached. Every input is validated before anything is written; a deck that
//! is not the caller's is `"deck not found"` ([`load_deck`]).

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::auth::username::handle_of;
use crate::handlers::catalog::MAX_PACKS_PER_OPENING;
use crate::handlers::decks::{
    CreateDeckRequest, DeckOpeningSummary, MAX_DECK_DESCRIPTION, MAX_DECK_NAME, MAX_FORMAT,
    POOL_SECTION, UpdateDeckRequest, create_deck_for, deck_detail, deck_from_opening_for,
    delete_deck_row, load_deck, update_deck_meta,
};
use crate::handlers::precons::copy_precon_into_decks;

use super::deck_cards::{DeckCardItem, DeckCardResult, Direction, apply, plan};
use super::decks::{DeckSummary, SectionSummary, section_summaries};
use super::precons::MAX_SLUG_CHARS;
use super::product_analysis::MAX_ID_CHARS as MAX_PRODUCT_ID_CHARS;
use super::{
    DECK_CONFIRMATION, ToolContext, ToolFailure, check_len, check_range, input_schema, rate,
    required, resolve_deck_id, resolve_folder_id, resolve_game, trimmed, write,
};

pub const CREATE_NAME: &str = "create_deck";
pub const UPDATE_NAME: &str = "update_deck";
pub const DELETE_NAME: &str = "delete_deck";

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct CreateDeckInput {
    /// Required unless `from_precon` or `from_opening` is given (then it renames the source).
    #[schemars(length(max = 200))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub name: Option<String>,
    /// A label from get_catalog_info's `formats`, e.g. "Commander" (else legality and
    /// analysis won't recognise it). Not with `from_precon`/`from_opening`.
    #[schemars(length(max = 50))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub format: Option<String>,
    /// Not with `from_precon`/`from_opening`.
    #[schemars(length(max = 4000))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub description: Option<String>,
    /// A precon's `slug` (search_precons).
    #[schemars(length(max = 200))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub from_precon: Option<String>,
    #[serde(default)]
    pub from_opening: Option<FromOpeningInput>,
    #[schemars(length(max = 100))]
    #[serde(default)]
    pub cards: Vec<DeckCardItem>,
    /// Default "mtg", the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
    /// From list_deck_folders. Not with `from_precon`/`from_opening`: those start in no
    /// folder (file them later with move_deck_to_folder).
    #[schemars(range(min = 1))]
    #[serde(default)]
    #[schemars(with = "i64")]
    pub folder_id: Option<i64>,
}

// `create_deck`'s `from_opening`: the seeded opening to replay and save.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct FromOpeningInput {
    #[schemars(length(min = 1, max = 200))]
    pub product_id: String,
    #[schemars(range(min = 0, max = 4_294_967_295_i64))]
    pub seed: i64,
    /// Default 1.
    #[schemars(range(min = 1, max = 36))]
    #[serde(default)]
    #[schemars(with = "u32")]
    pub copies: Option<u32>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct UpdateDeckInput {
    /// From list_decks.
    #[schemars(range(min = 1))]
    pub deck_id: i64,
    #[schemars(length(max = 200))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub name: Option<String>,
    /// A label from get_catalog_info's `formats` (else legality and analysis won't
    /// recognise it).
    #[schemars(length(max = 50))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub format: Option<String>,
    #[schemars(length(max = 4000))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub description: Option<String>,
    /// Default "mtg", the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct DeleteDeckInput {
    /// From list_decks.
    #[schemars(range(min = 1))]
    pub deck_id: i64,
    /// Default "mtg", the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct CreateDeckOutput {
    pub deck: DeckSummary,
    /// Every section of the new deck, in order.
    pub sections: Vec<SectionSummary>,
    /// The outcome of each of `cards`, when given (as add_deck_cards reports them).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub items: Option<Vec<DeckCardResult>>,
    /// With `from_opening`: the simulated opening the pool was saved from, its `note` and the
    /// opening's own `caveats` — show them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub opening: Option<DeckOpeningSummary>,
}

#[derive(Debug, Serialize)]
pub struct DeleteDeckOutput {
    pub deleted: DeletedDeck,
}

#[derive(Debug, Serialize)]
pub struct DeletedDeck {
    pub deck_id: i32,
    pub name: String,
    /// Copies the deck held (maybeboard excluded) when it was deleted.
    pub card_count: i64,
}

pub fn create_tool() -> Tool {
    Tool::new(
        CREATE_NAME,
        format!(
            "Create a deck for the user from at most one source. None: `name` it; it gets the \
             usual empty sections (\"Commander\", \"Creatures\", \"Lands\", …, \
             \"Maybeboard\"). `from_precon`: a copy of that precon's cards (the commander in \
             \"Commander\", the rest by type, its sideboard in \"Sideboard\"), format and \
             description (change those with update_deck). `from_opening` (the \
             product_id, seed and copies of a get_product_analysis kind \"open\" result, \
             replayed exactly): a format-less deck with every card in a maybeboard section \
             \"{POOL_SECTION}\" beside an empty \"Mainboard\" to build in (move_deck_cards; analysis skips the pool). The pool is \
             one simulated opening, not the contents of a real copy, and cards the user does \
             not own: nothing is added to the collection, and add_deck_to_collection on it \
             would add the cards moved into the deck as if owned — say so, and show the \
             result's `note` and `caveats`. `from_opening` is rate limited: {} calls a minute, \
             shared with {}. `cards` (as add_deck_cards takes them) are added after the deck \
             is created, not atomically: if they fail, the deck still exists (the error gives \
             its `deck_id`) — use add_deck_cards, never create_deck again. \
             {DECK_CONFIRMATION}",
            rate::OPENING_DECK.class.per_minute(),
            rate::OPENING_DECK.shared_with,
        ),
        input_schema::<CreateDeckInput>(),
    )
    .with_title("Create deck")
    .with_annotations(write("Create deck", false))
}

pub fn update_tool() -> Tool {
    Tool::new(
        UPDATE_NAME,
        format!(
            "Change a deck's `name`, `format` or `description` (at least one; omitted = \
             unchanged; \"\" clears format or description; a name cannot be blank). A \
             description is replaced whole: edit from get_deck's text. {DECK_CONFIRMATION}"
        ),
        input_schema::<UpdateDeckInput>(),
    )
    .with_title("Update deck")
    .with_annotations(write("Update deck", true))
}

pub fn delete_tool() -> Tool {
    Tool::new(
        DELETE_NAME,
        format!(
            "Delete one of the user's decks with all its sections and cards. This cannot be \
             undone. Show the user the deck's name and card count (get_deck); the confirmation \
             must name that deck. {DECK_CONFIRMATION}"
        ),
        input_schema::<DeleteDeckInput>(),
    )
    .with_title("Delete deck")
    .with_annotations(write("Delete deck", true))
}

/// Refuse an over-long optional text field (trimmed); blank passes (it clears or is absent).
fn check_text(field: &str, value: Option<&str>, max: usize) -> Result<(), ToolFailure> {
    match trimmed(value) {
        Some(value) => check_len(field, value, max),
        None => Ok(()),
    }
}

pub async fn create(
    ctx: &ToolContext<'_>,
    input: CreateDeckInput,
) -> Result<CreateDeckOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    // Everything is validated before the deck exists.
    let name = trimmed(input.name.as_deref()).map(str::to_string);
    check_text("name", name.as_deref(), MAX_DECK_NAME)?;
    check_text("format", input.format.as_deref(), MAX_FORMAT)?;
    check_text(
        "description",
        input.description.as_deref(),
        MAX_DECK_DESCRIPTION,
    )?;
    let from_precon = trimmed(input.from_precon.as_deref());
    check_text("from_precon", from_precon, MAX_SLUG_CHARS)?;
    let planned = plan(&input.cards, Direction::Add, 0)?;
    let has_cards = !planned.is_empty();
    let folder_id = input.folder_id.map(resolve_folder_id).transpose()?;
    // Exactly one source per call: a deck is a precon copy, a saved pool, or a named blank.
    if from_precon.is_some() && input.from_opening.is_some() {
        return Err(ToolFailure::new(
            "give at most one of from_precon and from_opening: a deck starts from one source",
        ));
    }
    if from_precon.is_some() && folder_id.is_some() {
        return Err(ToolFailure::new(
            "folder_id cannot be given with from_precon: a precon copy starts in no folder; \
             file it afterwards with move_deck_to_folder",
        ));
    }
    let opening = input
        .from_opening
        .as_ref()
        .map(|opening| {
            if folder_id.is_some() {
                return Err(ToolFailure::new(
                    "folder_id cannot be given with from_opening: a pool starts in no folder; \
                     file it afterwards with move_deck_to_folder",
                ));
            }
            if trimmed(input.format.as_deref()).is_some()
                || trimmed(input.description.as_deref()).is_some()
            {
                return Err(ToolFailure::new(
                    "format and description cannot be given with from_opening: a pool is \
                     format-less and its description records the opening; change them \
                     afterwards with update_deck",
                ));
            }
            opening_inputs(opening)
        })
        .transpose()?;
    let user_id = ctx.principal.user.id;

    let mut summary = None;
    let deck = match (from_precon, opening) {
        (None, Some((product_id, seed, copies))) => {
            // The REST route's Import class, charged after every shape check and before the
            // product is read — a refused call reads and writes nothing.
            rate::OPENING_DECK.charge(ctx, CREATE_NAME).await?;
            let (deck, opening) =
                deck_from_opening_for(ctx.state, user_id, &game, product_id, seed, copies, name)
                    .await?;
            summary = Some(opening);
            deck
        }
        (Some(slug), _) => {
            if trimmed(input.format.as_deref()).is_some()
                || trimmed(input.description.as_deref()).is_some()
            {
                return Err(ToolFailure::new(
                    "format and description cannot be given with from_precon: the copy takes \
                     the precon's format and description; change them afterwards with \
                     update_deck",
                ));
            }
            copy_precon_into_decks(ctx.state, user_id, &game, slug, name).await?
        }
        (None, None) => {
            let Some(name) = name else {
                return Err(ToolFailure::new(
                    "name is required unless from_precon or from_opening is given",
                ));
            };
            create_deck_for(
                ctx.state,
                user_id,
                &game,
                CreateDeckRequest {
                    name,
                    description: input.description,
                    format: input.format,
                    folder_id,
                },
            )
            .await?
        }
    };

    let items = if has_cards {
        match apply(ctx, &game, &deck, planned, Direction::Add).await {
            Ok((_, items)) => Some(items),
            Err(failure) => {
                return Err(ToolFailure::new(cards_not_added(
                    deck.id, &deck.name, &failure.0,
                )));
            }
        }
    } else {
        None
    };
    let detail = deck_detail(ctx.state, &deck, handle_of(&ctx.principal.user)).await?;
    Ok(CreateDeckOutput {
        deck: DeckSummary::of(ctx, &deck).await?,
        sections: section_summaries(&detail),
        items,
        opening: summary,
    })
}

/// `from_opening`'s arguments, shape-checked like get_product_analysis' kind "open": the
/// product id trimmed and capped, the seed a u32, `copies` within `1..=36`.
fn opening_inputs(input: &FromOpeningInput) -> Result<(&str, u32, u32), ToolFailure> {
    let product_id = required("product_id", &input.product_id, MAX_PRODUCT_ID_CHARS)?;
    let seed = u32::try_from(input.seed)
        .map_err(|_| ToolFailure::new("seed must be between 0 and 4294967295"))?;
    let copies = check_range("copies", input.copies.unwrap_or(1), MAX_PACKS_PER_OPENING)?;
    Ok((product_id, seed, copies))
}

/// The failure `create_deck` reports when its `cards` fail after the deck was created: the
/// deck exists (a retry of create_deck would make a second one), none of the cards were
/// added (the card write is one transaction), and add_deck_cards on its `deck_id` is the way
/// on.
fn cards_not_added(deck_id: i32, name: &str, error: &str) -> String {
    format!(
        "the deck '{name}' was created (deck_id {deck_id}), but its cards were not added: \
         {error}. Do not call create_deck again — that would make a second deck; add the \
         cards to deck_id {deck_id} with add_deck_cards instead."
    )
}

pub async fn update(
    ctx: &ToolContext<'_>,
    input: UpdateDeckInput,
) -> Result<DeckSummary, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let deck_id = resolve_deck_id(input.deck_id)?;
    if input.name.is_none() && input.format.is_none() && input.description.is_none() {
        return Err(ToolFailure::new(
            "give at least one of name, format or description",
        ));
    }
    if input.name.as_deref().is_some_and(|n| n.trim().is_empty()) {
        return Err(ToolFailure::new("name must not be blank"));
    }
    check_text("name", input.name.as_deref(), MAX_DECK_NAME)?;
    check_text("format", input.format.as_deref(), MAX_FORMAT)?;
    check_text(
        "description",
        input.description.as_deref(),
        MAX_DECK_DESCRIPTION,
    )?;

    let deck = load_deck(ctx.state, ctx.principal.user.id, &game, deck_id).await?;
    // The core replaces all three fields, so an omitted one is sent as it stands.
    let request = UpdateDeckRequest {
        name: input.name.unwrap_or_else(|| deck.name.clone()),
        description: input.description.or_else(|| deck.description.clone()),
        format: input.format.or_else(|| deck.format.clone()),
    };
    let updated = update_deck_meta(ctx.state, deck, request).await?;
    DeckSummary::of(ctx, &updated).await
}

pub async fn delete(
    ctx: &ToolContext<'_>,
    input: DeleteDeckInput,
) -> Result<DeleteDeckOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let deck_id = resolve_deck_id(input.deck_id)?;
    let deck = load_deck(ctx.state, ctx.principal.user.id, &game, deck_id).await?;
    // Counted before the delete, for the answer.
    let header = DeckSummary::of(ctx, &deck).await?;
    delete_deck_row(ctx.state, &deck).await?;
    Ok(DeleteDeckOutput {
        deleted: DeletedDeck {
            deck_id: deck.id,
            name: deck.name,
            card_count: header.card_count,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_failure_after_create_names_the_deck_that_exists() {
        let message = cards_not_added(42, "Dragons", "a deck can have at most 200 sections");
        assert!(message.contains("deck_id 42"), "{message}");
        assert!(message.contains("'Dragons' was created"), "{message}");
        assert!(message.contains("at most 200 sections"), "{message}");
        assert!(
            message.contains("Do not call create_deck again"),
            "{message}"
        );
        assert!(message.contains("add_deck_cards"), "{message}");
    }
}
