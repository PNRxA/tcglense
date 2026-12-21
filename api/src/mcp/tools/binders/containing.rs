//! `find_binders_with_card`: which of the user's binders hold a card — the card page's "in your
//! binders" read (`GET /api/binders/{game}/containing/{id}`) through its one core,
//! [`binders_containing_for`], asked for **any printing** ([`BinderCardMatch::AnyPrinting`],
//! the deck lookup's identity rule): an assistant's card id is usually the newest printing of
//! a name from search_cards, while the copy in the binder is whichever printing the user owns.
//! The REST route still matches the exact printing. Copies only — a reserved gap is not a copy.
//!
//! A read in the General class (as on REST). Bounded by the caller's binders (at most 100 a
//! game, all listed, exact `total`) and, per printing, at most [`MAX_LOCATIONS`] locators with
//! the rest counted.

use std::collections::{HashMap, HashSet};

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
use serde::{Deserialize, Serialize};

use crate::entities::{card, prelude::Card};
use crate::error::AppError;
use crate::handlers::binders::{
    BinderCardMatch, BinderWithCard, binders_containing_for, display_order,
};
use crate::handlers::shared::{CardResponse, load_card};

use super::super::super::dto::CardLine;
use super::super::deck_cards::MAX_CARD_ID_CHARS;
use super::super::{ToolContext, ToolFailure, input_schema, read_only, required, resolve_game};
use super::at;

pub const NAME: &str = "find_binders_with_card";
/// Most locators listed per printing in one binder; the rest are counted.
pub const MAX_LOCATIONS: usize = 25;

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct FindBindersWithCardInput {
    /// From search_cards or list_printings.
    #[schemars(length(min = 1, max = 200))]
    pub card_id: String,
    /// Default "mtg", the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct FindBindersWithCardOutput {
    /// The card asked about (the exact printing named).
    pub card: CardLine,
    pub binders: Vec<BinderWithCopies>,
    pub total: usize,
}

/// One binder holding the card.
#[derive(Debug, Serialize)]
pub struct BinderWithCopies {
    pub binder_id: i32,
    pub name: String,
    pub linked: bool,
    pub url: String,
    /// Regular copies (any printing).
    pub quantity: i64,
    /// Foil copies (any printing).
    pub foil_quantity: i64,
    pub printings: Vec<PrintingInBinder>,
}

/// One exact printing a binder holds of the card.
#[derive(Debug, Serialize)]
pub struct PrintingInBinder {
    pub card_id: String,
    pub set_code: String,
    pub collector_number: String,
    pub quantity: i64,
    pub foil_quantity: i64,
    /// Where its copies sit, in reading order (a foil copy marked).
    pub at: Vec<String>,
    /// Copies not listed in `at`.
    #[serde(skip_serializing_if = "is_zero")]
    pub at_omitted: usize,
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde's `skip_serializing_if` passes `&usize`
fn is_zero(n: &usize) -> bool {
    *n == 0
}

pub fn tool() -> Tool {
    Tool::new(
        NAME,
        "Which of the user's binders hold a card — any printing of it — most recently updated \
         first: each binder's copies (regular, foil) and, per exact printing, where they sit \
         (`at`, e.g. \"page 3, pocket 5\", \"cover, pocket 1\"; up to 25 listed, the rest \
         counted in `at_omitted`). Copies only: a gap reserved for the card is not one \
         (get_binder lists gaps).",
        input_schema::<FindBindersWithCardInput>(),
    )
    .with_title("Find binders with card")
    .with_annotations(read_only("Find binders with card"))
}

pub async fn run(
    ctx: &ToolContext<'_>,
    input: FindBindersWithCardInput,
) -> Result<FindBindersWithCardOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let card_id = required("card_id", &input.card_id, MAX_CARD_ID_CHARS)?;
    // The REST route's own lookup: an unknown card is its "card '…' not found".
    let card = load_card(ctx.state, &game, card_id).await?;
    let found = binders_containing_for(
        ctx.state,
        ctx.principal.user.id,
        &game,
        &card,
        BinderCardMatch::AnyPrinting,
    )
    .await?;

    // The printings found, named by one read (bounded by the card's printings).
    let ids: Vec<i32> = found
        .iter()
        .flat_map(|b| b.slots.iter().map(|slot| slot.card_id))
        .collect::<HashSet<i32>>()
        .into_iter()
        .collect();
    let printings: HashMap<i32, card::Model> = Card::find()
        .filter(card::Column::Id.is_in(ids))
        .all(&ctx.state.db)
        .await
        .map_err(|e| ToolFailure::from(AppError::from(e)))?
        .into_iter()
        .map(|c| (c.id, c))
        .collect();

    let binders: Vec<BinderWithCopies> = found
        .into_iter()
        .map(|found| shape(ctx, found, &printings))
        .collect();
    Ok(FindBindersWithCardOutput {
        card: CardLine::from(CardResponse::from(card)),
        total: binders.len(),
        binders,
    })
}

/// One binder's matching slots, grouped per printing in reading order of its first copy.
fn shape(
    ctx: &ToolContext<'_>,
    found: BinderWithCard,
    printings: &HashMap<i32, card::Model>,
) -> BinderWithCopies {
    let BinderWithCard { binder, mut slots } = found;
    slots.sort_by_key(|slot| display_order(slot.position));
    let mut rows: Vec<(i32, PrintingInBinder)> = Vec::new();
    let (mut quantity, mut foil_quantity) = (0i64, 0i64);
    for slot in slots {
        if slot.foil {
            foil_quantity += 1;
        } else {
            quantity += 1;
        }
        let index = match rows.iter().position(|(id, _)| *id == slot.card_id) {
            Some(index) => index,
            None => {
                let printing = printings.get(&slot.card_id);
                rows.push((
                    slot.card_id,
                    PrintingInBinder {
                        card_id: printing.map(|c| c.external_id.clone()).unwrap_or_default(),
                        set_code: printing.map(|c| c.set_code.clone()).unwrap_or_default(),
                        collector_number: printing
                            .map(|c| c.collector_number.clone())
                            .unwrap_or_default(),
                        quantity: 0,
                        foil_quantity: 0,
                        at: Vec::new(),
                        at_omitted: 0,
                    },
                ));
                rows.len() - 1
            }
        };
        let row = &mut rows[index].1;
        if slot.foil {
            row.foil_quantity += 1;
        } else {
            row.quantity += 1;
        }
        if row.at.len() < MAX_LOCATIONS {
            let place = at(slot.position, binder.rows, binder.cols);
            row.at.push(if slot.foil {
                format!("{place} (foil)")
            } else {
                place
            });
        } else {
            row.at_omitted += 1;
        }
    }
    BinderWithCopies {
        url: ctx.links.binder_page(&binder.game, binder.id),
        binder_id: binder.id,
        name: binder.name,
        linked: binder.linked,
        quantity,
        foil_quantity,
        printings: rows.into_iter().map(|(_, row)| row).collect(),
    }
}
