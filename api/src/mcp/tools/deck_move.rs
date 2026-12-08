//! `move_deck_cards`: move a printing's whole row (regular + foil) from one section of a
//! deck to another, merging into a row the target already holds — per item, through the
//! REST move's core ([`crate::handlers::decks::move_deck_card_between`]).
//!
//! Sections are addressed by name ([`super::deck_sections`]): `from_section` omitted is the
//! single section holding that printing (the removal rule); a `to_section` the deck lacks is
//! created first (the add rule).
//!
//! A write tool: `server.rs`'s dispatch refuses it for a read-only credential before `run`
//! is reached.

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::Deserialize;

use crate::handlers::decks::{load_deck, move_deck_card_between};
use crate::handlers::shared::CardResponse;

use super::super::dto::CardLine;
use super::deck_cards::{
    DeckCardResult, DeckCardsOutput, MAX_CARD_ID_CHARS, MAX_DECK_ITEMS, deck_ref, unknown_card,
};
use super::deck_sections::{DeckSections, holding_sections, sole_holder};
use super::decks::MAX_SECTION_CHARS;
use super::{
    DECK_CONFIRMATION, ToolContext, ToolFailure, app_error_message, cards_by_external_id,
    input_schema, resolve_deck_id, resolve_game, trimmed, write,
};

pub const NAME: &str = "move_deck_cards";

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct MoveDeckCardsInput {
    /// The deck's `deck_id`, as returned by list_decks.
    #[schemars(range(min = 1))]
    pub deck_id: i64,
    /// The moves, 1–100 items.
    #[schemars(length(min = 1, max = 100))]
    pub items: Vec<MoveItem>,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct MoveItem {
    /// The card's `id` (from get_deck) — the exact printing.
    #[schemars(length(min = 1, max = 200))]
    pub card_id: String,
    /// The section to move it to, by name (case-insensitive); created when the deck has
    /// none by that name.
    #[schemars(length(min = 1, max = 100))]
    pub to_section: String,
    /// The section to move it from, by name. Omitted = the one section holding it.
    #[schemars(length(max = 100))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub from_section: Option<String>,
}

pub fn tool() -> Tool {
    Tool::new(
        NAME,
        format!(
            "Move cards between sections of one of the user's decks — e.g. into \
             \"Commander\" to make a card the commander, or into \"Sideboard\" or \
             \"Maybeboard\". Each item moves one printing's whole row (regular and foil \
             copies) from `from_section` (omitted = the one section holding it) to \
             `to_section`, merging into a row already there; a `to_section` the deck does not \
             have yet is created (listed in `created_sections`). The command zone is the \
             section named \"Commander\" (the deck's commander, colours and legality are read \
             from it), \"Sideboard\" is the sideboard and \"Maybeboard\" sits outside the \
             deck. Returns each card's resulting counts in `to_section`. {DECK_CONFIRMATION}"
        ),
        input_schema::<MoveDeckCardsInput>(),
    )
    .with_title("Move deck cards")
    .with_annotations(write("Move deck cards", false))
}

/// A validated move: the trimmed id and section names.
struct Planned {
    card_id: String,
    to_section: String,
    from_section: Option<String>,
}

/// Validate every item before anything is written: one out-of-range item rejects the call.
fn plan(input: &MoveDeckCardsInput) -> Result<Vec<Planned>, ToolFailure> {
    if input.items.is_empty() || input.items.len() > MAX_DECK_ITEMS {
        return Err(ToolFailure::new(format!(
            "items must contain between 1 and {MAX_DECK_ITEMS} entries"
        )));
    }
    input
        .items
        .iter()
        .map(|item| {
            let card_id = item.card_id.trim();
            if card_id.is_empty() {
                return Err(ToolFailure::new("every item needs a card_id"));
            }
            if card_id.chars().count() > MAX_CARD_ID_CHARS {
                return Err(ToolFailure::new(format!(
                    "card_id must be at most {MAX_CARD_ID_CHARS} characters"
                )));
            }
            let Some(to_section) = trimmed(Some(&item.to_section)) else {
                return Err(ToolFailure::new(format!(
                    "every item needs a to_section (card_id {card_id})"
                )));
            };
            let from_section = trimmed(item.from_section.as_deref());
            for name in std::iter::once(to_section).chain(from_section) {
                if name.chars().count() > MAX_SECTION_CHARS {
                    return Err(ToolFailure::new(format!(
                        "section names must be at most {MAX_SECTION_CHARS} characters \
                         (card_id {card_id})"
                    )));
                }
            }
            Ok(Planned {
                card_id: card_id.to_string(),
                to_section: to_section.to_string(),
                from_section: from_section.map(str::to_string),
            })
        })
        .collect()
}

pub async fn run(
    ctx: &ToolContext<'_>,
    input: MoveDeckCardsInput,
) -> Result<DeckCardsOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let deck_id = resolve_deck_id(input.deck_id)?;
    let planned = plan(&input)?;
    let deck = load_deck(ctx.state, ctx.principal.user.id, &game, deck_id).await?;

    let ids: Vec<String> = planned.iter().map(|p| p.card_id.clone()).collect();
    let cards = cards_by_external_id(ctx.state, &game, ids).await?;
    let mut sections = DeckSections::load(ctx.state, &deck).await?;
    let unnamed: Vec<i32> = planned
        .iter()
        .filter(|p| p.from_section.is_none())
        .filter_map(|p| cards.get(&p.card_id).map(|c| c.id))
        .collect();
    let holders = holding_sections(ctx.state, &deck, unnamed).await?;

    // Resolve every source first; only the items that survive create target sections.
    let mut sources: Vec<Result<i32, String>> = Vec::with_capacity(planned.len());
    let mut to_create: Vec<String> = Vec::new();
    for item in &planned {
        let Some(card) = cards.get(&item.card_id) else {
            sources.push(Err(unknown_card(&item.card_id)));
            continue;
        };
        let source = match &item.from_section {
            Some(name) => sections
                .find(name)
                .map(|s| s.id)
                .ok_or_else(|| sections.unknown(name)),
            None => sole_holder(&sections, holders.get(&card.id), "from_section").map(|s| s.id),
        };
        if source.is_ok()
            && sections.find(&item.to_section).is_none()
            && !to_create
                .iter()
                .any(|n| n.eq_ignore_ascii_case(&item.to_section))
        {
            to_create.push(item.to_section.clone());
        }
        sources.push(source);
    }
    let created_sections = sections
        .create_missing(ctx.state, &deck, &to_create)
        .await?;

    let mut items = Vec::with_capacity(planned.len());
    for (item, source) in planned.into_iter().zip(sources) {
        let card = cards.get(&item.card_id);
        let line = card.map(|c| CardLine::from(CardResponse::from(c.clone())));
        let (Some(card), Ok(from_id)) = (card, source.clone()) else {
            let error = source.err().unwrap_or_else(|| unknown_card(&item.card_id));
            items.push(DeckCardResult::failed(item.card_id, line, error));
            continue;
        };
        let Some(target) = sections.find(&item.to_section) else {
            items.push(DeckCardResult::failed(
                item.card_id,
                line,
                sections.unknown(&item.to_section),
            ));
            continue;
        };
        match move_deck_card_between(ctx.state, &deck, card.id, from_id, target.id).await {
            Ok(counts) => items.push(DeckCardResult {
                card_id: item.card_id,
                card: line,
                section: Some(target.name.clone()),
                quantity: Some(counts.quantity),
                foil_quantity: Some(counts.foil_quantity),
                error: None,
            }),
            Err(error) => items.push(DeckCardResult::failed(
                item.card_id,
                line,
                app_error_message(&error),
            )),
        }
    }
    Ok(DeckCardsOutput {
        deck: deck_ref(ctx, &deck).await?,
        created_sections,
        items,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(items: Vec<(&str, &str, Option<&str>)>) -> MoveDeckCardsInput {
        MoveDeckCardsInput {
            deck_id: 1,
            items: items
                .into_iter()
                .map(|(card_id, to, from)| MoveItem {
                    card_id: card_id.to_string(),
                    to_section: to.to_string(),
                    from_section: from.map(str::to_string),
                })
                .collect(),
            game: None,
        }
    }

    #[test]
    fn caps_refuse_the_whole_call() {
        assert!(plan(&input(vec![])).is_err());
        assert!(plan(&input(vec![("a", " ", None)])).is_err());
        assert!(plan(&input(vec![("a", &"s".repeat(101), None)])).is_err());
        assert!(plan(&input(vec![("a", "Lands", Some(&"s".repeat(101)))])).is_err());
        let many = (0..101).map(|_| ("a", "Lands", None)).collect();
        assert!(plan(&input(many)).is_err());
        let planned = plan(&input(vec![(" a ", " Lands ", Some(" "))])).expect("valid");
        assert_eq!(planned[0].to_section, "Lands");
        assert_eq!(planned[0].from_section, None);
    }
}
