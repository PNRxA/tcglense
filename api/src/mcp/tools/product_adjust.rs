//! `add_products` / `remove_products`: move the caller's sealed-product counts on the
//! collection or the wish list **by** a delta per item, through the sealed-product `adjust`
//! core ([`crate::handlers::shared::adjust_product_holding`] — atomic, saturating at zero,
//! deleting a row whose counts both reach zero, owing the `PUT`'s side effects only when
//! something was written). The sealed twins of `add_cards` / `remove_cards`: the list
//! argument, item cap, quantity range and delta planning are `adjust`'s own helpers. Never
//! an absolute set.
//!
//! A sealed-product holding counts sealed copies, never the cards inside: adding a product
//! adds no cards (that is `add_cards` with the ids from `get_product`, or
//! `add_deck_to_collection` for a deck product).
//!
//! Both are write tools: `server.rs`'s dispatch refuses them for a read-only credential
//! before `run` is reached.
//!
//! With `preview: true` ([`super::preview`]) every item runs through the core's `_in` form
//! ([`adjust_product_holding_in`]) on one transaction that is then rolled back — a later item
//! sees an earlier one's change — and the side effects a write owes (`after_product_write`)
//! are skipped.

use std::collections::HashMap;

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
use serde::{Deserialize, Serialize};

use crate::entities::{prelude::Product, product};
use crate::error::AppError;
use crate::handlers::shared::{
    HoldingDelta, adjust_product_holding, adjust_product_holding_in, product_response, set_name_map,
};

use super::adjust::{
    Direction, HoldingList, MAX_ITEM_QUANTITY, MAX_ITEMS, check_item_count, item_delta,
};
use super::product_holdings::NOTE;
use super::products::{MAX_ID_CHARS, ProductSummary};
use super::{
    PRODUCT_CONFIRMATION, ToolContext, ToolFailure, app_error_message, input_schema, item_id,
    preview, resolve_game, write,
};

pub const ADD_NAME: &str = "add_products";
pub const REMOVE_NAME: &str = "remove_products";

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct AdjustProductsInput {
    /// Which list to change: "collection" (default) or "wishlist".
    #[serde(default)]
    #[schemars(with = "HoldingList")]
    pub list: Option<HoldingList>,
    /// The changes, 1–50 items. Each moves one sealed product's count by `quantity`.
    #[schemars(length(min = 1, max = MAX_ITEMS))]
    pub items: Vec<AdjustProductItem>,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
    /// true to preview: nothing is written, and the answer is what the call would return, marked `preview: true`. Default false.
    #[serde(default)]
    #[schemars(with = "bool")]
    pub preview: Option<bool>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct AdjustProductItem {
    /// The sealed product's `id` (from search_products or get_product).
    #[schemars(length(min = 1, max = MAX_ID_CHARS))]
    pub product_id: String,
    /// How many sealed copies to add or remove (a delta, not a total): 1–100, default 1.
    #[schemars(range(min = 1, max = MAX_ITEM_QUANTITY))]
    #[serde(default)]
    #[schemars(with = "u32")]
    pub quantity: Option<u32>,
    /// true to change the foil count instead of the regular one. Default false.
    #[serde(default)]
    #[schemars(with = "bool")]
    pub foil: Option<bool>,
}

#[derive(Debug, Serialize)]
pub struct AdjustProductsOutput {
    pub list: HoldingList,
    pub items: Vec<AdjustProductResult>,
    /// What the counts mean.
    pub note: &'static str,
    /// Present (true) only on a preview: nothing was written.
    #[serde(skip_serializing_if = "preview::is_false")]
    pub preview: bool,
}

/// One item's outcome. `quantity` / `foil_quantity` are the product's resulting sealed-copy
/// counts on the list (after this change); both `null` when the item failed (`error`). Like
/// the card tools' items there is no "changed" flag — the core's `wrote` is true for a
/// matching UPDATE that moved no count (removing regular copies from a foil-only row) — so
/// the resulting counts are the contract: an unheld product's removal reads 0/0.
#[derive(Debug, Serialize)]
pub struct AdjustProductResult {
    pub product_id: String,
    pub product: Option<ProductSummary>,
    pub quantity: Option<i32>,
    pub foil_quantity: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// What the descriptions say about the cards inside a product.
const NOT_ITS_CARDS: &str = "A sealed-product holding counts sealed copies, never the cards \
     inside: adding a product does not add its cards (for those use add_cards with the card \
     ids from get_product, or add_deck_to_collection for a deck product).";

pub fn add_tool() -> Tool {
    Tool::new(
        ADD_NAME,
        format!(
            "Add sealed copies of products (booster boxes and packs, bundles, Commander decks, \
             …) to the user's collection (default) or wish list. Each item adds `quantity` \
             copies (a delta, never a total) of one product (its `id` from search_products), \
             to the foil count when `foil` is true. {NOT_ITS_CARDS} Returns each product's \
             resulting counts; an unknown product_id is reported on its item and the other \
             items still apply. `preview: true` answers the same without writing anything. \
             {PRODUCT_CONFIRMATION}"
        ),
        input_schema::<AdjustProductsInput>(),
    )
    .with_title("Add products")
    .with_annotations(write("Add products", false))
}

pub fn remove_tool() -> Tool {
    Tool::new(
        REMOVE_NAME,
        format!(
            "Remove sealed copies of products from the user's collection (default) or wish \
             list. Each item removes `quantity` copies (a delta, never a total) of one \
             product, from the foil count when `foil` is true. A count never goes below zero \
             — removing more than are held leaves zero — and a product with no copies left \
             is removed from the list, so report the resulting counts this returns rather \
             than assuming — `preview: true` returns them without writing anything. \
             {NOT_ITS_CARDS} {PRODUCT_CONFIRMATION}"
        ),
        input_schema::<AdjustProductsInput>(),
    )
    .with_title("Remove products")
    .with_annotations(write("Remove products", true))
}

/// A validated item: the trimmed id and the signed delta to apply.
struct Planned {
    product_id: String,
    delta: HoldingDelta,
}

/// Validate every item before anything is written: one out-of-range item rejects the call.
fn plan(input: &AdjustProductsInput, direction: Direction) -> Result<Vec<Planned>, ToolFailure> {
    check_item_count(input.items.len())?;
    input
        .items
        .iter()
        .map(|item| {
            let product_id = item_id("product_id", &item.product_id, MAX_ID_CHARS)?;
            let delta = item_delta(
                "product_id",
                product_id,
                item.quantity,
                item.foil,
                direction,
            )?;
            Ok(Planned {
                product_id: product_id.to_string(),
                delta,
            })
        })
        .collect()
}

/// One read for a batch of products by external id (`game`-scoped), keyed by that id. An id
/// the catalog does not hold is simply absent — the caller's per-item error.
async fn products_by_external_id(
    ctx: &ToolContext<'_>,
    game: &str,
    ids: Vec<String>,
) -> Result<HashMap<String, product::Model>, ToolFailure> {
    Ok(Product::find()
        .filter(product::Column::Game.eq(game))
        .filter(product::Column::ExternalId.is_in(ids))
        .all(&ctx.state.db)
        .await
        .map_err(|e| ToolFailure::from(AppError::from(e)))?
        .into_iter()
        .map(|product| (product.external_id.clone(), product))
        .collect())
}

pub async fn run(
    ctx: &ToolContext<'_>,
    input: AdjustProductsInput,
    direction: Direction,
) -> Result<AdjustProductsOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let list = input.list.unwrap_or_default();
    let is_preview = preview::requested(input.preview);
    let planned = plan(&input, direction)?;

    // One read for every item's product (the summaries, and an unknown id's per-item
    // error), and one for the set names that dress them.
    let ids: Vec<String> = planned.iter().map(|p| p.product_id.clone()).collect();
    let products = products_by_external_id(ctx, &game, ids).await?;
    let names = set_name_map(ctx.state, &game).await?;

    let user_id = ctx.principal.user.id;
    // A preview runs every item on one transaction, discarded below.
    let txn = preview::begin_if(ctx.state, is_preview).await?;
    let mut items = Vec::with_capacity(planned.len());
    for Planned { product_id, delta } in planned {
        let Some(product) = products.get(&product_id) else {
            items.push(AdjustProductResult {
                product_id: product_id.clone(),
                product: None,
                quantity: None,
                foil_quantity: None,
                error: Some(format!(
                    "unknown product_id '{product_id}'; use an id returned by search_products"
                )),
            });
            continue;
        };
        let summary =
            ProductSummary::new(ctx.links, &game, product_response(product.clone(), &names));
        let surface = list.surface();
        let result = match &txn {
            // The core without its side effects: nothing is kept, so nothing is owed.
            Some(txn) => {
                adjust_product_holding_in(txn, surface, user_id, &game, &product_id, delta).await
            }
            None => {
                adjust_product_holding(ctx.state, surface, user_id, &game, &product_id, delta).await
            }
        };
        match result {
            Ok(outcome) => items.push(AdjustProductResult {
                product_id,
                product: Some(summary),
                quantity: Some(outcome.counts.quantity),
                foil_quantity: Some(outcome.counts.foil_quantity),
                error: None,
            }),
            Err(error) => items.push(AdjustProductResult {
                product_id,
                product: Some(summary),
                quantity: None,
                foil_quantity: None,
                error: Some(app_error_message(&error)),
            }),
        }
    }
    preview::discard_if(txn).await?;
    Ok(AdjustProductsOutput {
        list,
        items,
        note: NOTE,
        preview: is_preview,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(items: Vec<(&str, Option<u32>, Option<bool>)>) -> AdjustProductsInput {
        AdjustProductsInput {
            list: None,
            items: items
                .into_iter()
                .map(|(id, quantity, foil)| AdjustProductItem {
                    product_id: id.to_string(),
                    quantity,
                    foil,
                })
                .collect(),
            game: None,
            preview: None,
        }
    }

    #[test]
    fn a_plan_is_signed_deltas_on_the_right_bucket() {
        let planned = plan(
            &input(vec![
                (" 900001 ", None, None),
                ("900002", Some(3), Some(true)),
            ]),
            Direction::Remove,
        )
        .expect("valid");
        assert_eq!(planned[0].product_id, "900001");
        assert_eq!(
            planned[0].delta,
            HoldingDelta {
                quantity: -1,
                foil_quantity: 0
            }
        );
        assert_eq!(
            planned[1].delta,
            HoldingDelta {
                quantity: 0,
                foil_quantity: -3
            }
        );
    }

    #[test]
    fn one_bad_item_refuses_the_whole_call() {
        assert!(plan(&input(vec![]), Direction::Add).is_err());
        let many = vec![("900001", None, None); 51];
        assert!(plan(&input(many), Direction::Add).is_err());
        for bad in [
            vec![("900001", None, None), ("900002", Some(0), None)],
            vec![("900001", Some(101), None)],
            vec![("  ", None, None)],
        ] {
            assert!(plan(&input(bad), Direction::Add).is_err());
        }
        let long = "9".repeat(201);
        let message = plan(&input(vec![(&long, None, None)]), Direction::Add)
            .err()
            .expect("refused")
            .0;
        assert!(
            message.contains("product_id must be at most 200"),
            "{message}"
        );
    }

    #[test]
    fn the_descriptions_keep_the_wording_rule_and_the_confirmation() {
        for tool in [add_tool(), remove_tool()] {
            let description = tool.description.as_deref().unwrap_or_default().to_string();
            assert!(description.contains(NOT_ITS_CARDS), "{}", tool.name);
            assert!(description.contains(PRODUCT_CONFIRMATION), "{}", tool.name);
        }
        assert!(NOT_ITS_CARDS.contains("never the cards"));
        assert!(NOT_ITS_CARDS.contains("add_deck_to_collection"));
        assert!(PRODUCT_CONFIRMATION.contains("explicit confirmation"));
        assert!(PRODUCT_CONFIRMATION.contains("which list"));
    }
}
