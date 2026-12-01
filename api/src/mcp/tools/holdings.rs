//! `get_holdings`: the caller's collection and wish-list counts for a batch of cards,
//! through the two surfaces' batch-count cores (`collection::owned_counts_map`,
//! `wishlist::wanted_counts_map` — the `POST …/owned` and `…/counts` reads).

use std::collections::HashSet;

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::handlers::{collection, wishlist};

use super::super::dto::Counts;
use super::{ToolContext, ToolFailure, input_schema, read_only, resolve_game};

pub const NAME: &str = "get_holdings";
/// Most card ids in one call (well under the cores' `MAX_OWNED_IDS`).
pub const MAX_CARD_IDS: usize = 100;

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct GetHoldingsInput {
    /// Card `id`s (from search_cards or list_printings), 1–100.
    #[schemars(length(min = 1, max = 100), inner(length(min = 1, max = 200)))]
    pub card_ids: Vec<String>,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct GetHoldingsOutput {
    pub holdings: Vec<CardHoldings>,
}

#[derive(Debug, Serialize)]
pub struct CardHoldings {
    pub card_id: String,
    pub collection: Counts,
    pub wishlist: Counts,
}

pub fn tool() -> Tool {
    Tool::new(
        NAME,
        "How many copies of each card the user has in their collection and on their wish \
         list, split into regular and foil. A card that is not held — or an unknown id — \
         reads as zero.",
        input_schema::<GetHoldingsInput>(),
    )
    .with_title("Get holdings")
    .with_annotations(read_only("Get holdings"))
}

pub async fn run(
    ctx: &ToolContext<'_>,
    input: GetHoldingsInput,
) -> Result<GetHoldingsOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    if input.card_ids.is_empty() || input.card_ids.len() > MAX_CARD_IDS {
        return Err(ToolFailure::new(format!(
            "card_ids must contain between 1 and {MAX_CARD_IDS} entries"
        )));
    }
    // Deduplicated, in the order given.
    let mut seen = HashSet::new();
    let ids: Vec<String> = input
        .card_ids
        .iter()
        .map(|id| id.trim().to_string())
        .filter(|id| !id.is_empty() && seen.insert(id.clone()))
        .collect();

    let user_id = ctx.principal.user.id;
    let owned = collection::owned_counts_map(ctx.state, user_id, &game, ids.clone()).await?;
    let wanted = wishlist::wanted_counts_map(ctx.state, user_id, &game, ids.clone()).await?;

    let holdings = ids
        .into_iter()
        .map(|card_id| CardHoldings {
            collection: owned
                .data
                .get(&card_id)
                .map(Counts::from)
                .unwrap_or_default(),
            wishlist: wanted
                .data
                .get(&card_id)
                .map(Counts::from)
                .unwrap_or_default(),
            card_id,
        })
        .collect();
    Ok(GetHoldingsOutput { holdings })
}
