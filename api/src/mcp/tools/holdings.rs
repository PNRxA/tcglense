//! `get_holdings`: the caller's collection and wish-list counts for a batch of cards,
//! through the two surfaces' batch-count cores (`collection::owned_counts_map`,
//! `wishlist::wanted_counts_map` — the `POST …/owned` and `…/counts` reads).
//!
//! With a `handle` it reads another user's **public** list instead — the MCP twin of the
//! public show-ghosts overlays (`POST /api/u/{handle}/{game}/owned` and
//! `…/wishlist/{game}/owned`), which run those same cores for the owner the public routes'
//! visibility gate resolves ([`public_list_owner`]). One list per call (`list`, default the
//! collection), because each list is its own public surface with its own flag: an unknown
//! handle and a list its owner keeps private are that list's one not-found, never an
//! existence oracle.

use std::collections::HashSet;

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::handlers::{collection, wishlist};

use super::super::dto::Counts;
use super::adjust::HoldingList;
use super::public_handle::{MAX_HANDLE_CHARS, public_handle, public_list_owner};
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
    /// Another user's public handle (e.g. "alice-0001", as in their profile link) to read
    /// the counts on their *public* list instead of the user's own. Omit for the user's own.
    #[schemars(length(max = MAX_HANDLE_CHARS))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub handle: Option<String>,
    /// Which list to read: "collection" or "wishlist". Without `handle`, omit it for both
    /// of the user's lists; with `handle`, one list per call (default "collection").
    #[serde(default)]
    #[schemars(with = "HoldingList")]
    pub list: Option<HoldingList>,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct GetHoldingsOutput {
    /// The public handle read; absent for the user's own lists.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub handle: Option<String>,
    pub holdings: Vec<CardHoldings>,
}

/// One card's counts on each list read (a list that was not read is absent).
#[derive(Debug, Serialize)]
pub struct CardHoldings {
    pub card_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub collection: Option<Counts>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wishlist: Option<Counts>,
}

pub fn tool() -> Tool {
    Tool::new(
        NAME,
        "How many copies of each card the user has in their collection and on their wish \
         list, split into regular and foil. A card that is not held — or an unknown id — \
         reads as zero. `list` narrows to one of the two. With `handle`, reads another \
         user's *public* list instead — one list per call (`list`, default \"collection\") — \
         e.g. \"which of these cards does alice own\"; an unknown handle and a list that is \
         not public are the same not-found.",
        input_schema::<GetHoldingsInput>(),
    )
    .with_title("Get holdings")
    .with_annotations(read_only("Get holdings"))
}

/// Which lists a call reads: both of the user's own by default, one with a handle.
fn lists_read(handle: Option<&str>, list: Option<HoldingList>) -> (bool, bool) {
    match (list, handle) {
        (Some(HoldingList::Collection), _) | (None, Some(_)) => (true, false),
        (Some(HoldingList::Wishlist), _) => (false, true),
        (None, None) => (true, true),
    }
}

/// The card ids, trimmed and deduplicated in the order given (blank ids dropped).
fn card_ids(card_ids: &[String]) -> Result<Vec<String>, ToolFailure> {
    if card_ids.is_empty() || card_ids.len() > MAX_CARD_IDS {
        return Err(ToolFailure::new(format!(
            "card_ids must contain between 1 and {MAX_CARD_IDS} entries"
        )));
    }
    let mut seen = HashSet::new();
    Ok(card_ids
        .iter()
        .map(|id| id.trim().to_string())
        .filter(|id| !id.is_empty() && seen.insert(id.clone()))
        .collect())
}

pub async fn run(
    ctx: &ToolContext<'_>,
    input: GetHoldingsInput,
) -> Result<GetHoldingsOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let ids = card_ids(&input.card_ids)?;
    let handle = public_handle(input.handle.as_deref())?;
    let (read_collection, read_wishlist) = lists_read(handle, input.list);

    // The owner: the caller, or the public list's owner through the public routes' own
    // visibility gate (the list read is the one gated).
    let user_id = match handle {
        Some(handle) => {
            let list = if read_wishlist {
                HoldingList::Wishlist
            } else {
                HoldingList::Collection
            };
            public_list_owner(ctx, list, handle, &game).await?
        }
        None => ctx.principal.user.id,
    };
    let owned = if read_collection {
        Some(collection::owned_counts_map(ctx.state, user_id, &game, ids.clone()).await?)
    } else {
        None
    };
    let wanted = if read_wishlist {
        Some(wishlist::wanted_counts_map(ctx.state, user_id, &game, ids.clone()).await?)
    } else {
        None
    };

    let holdings = ids
        .into_iter()
        .map(|card_id| CardHoldings {
            collection: owned.as_ref().map(|owned| {
                owned
                    .data
                    .get(&card_id)
                    .map(Counts::from)
                    .unwrap_or_default()
            }),
            wishlist: wanted.as_ref().map(|wanted| {
                wanted
                    .data
                    .get(&card_id)
                    .map(Counts::from)
                    .unwrap_or_default()
            }),
            card_id,
        })
        .collect();
    Ok(GetHoldingsOutput {
        handle: handle.map(str::to_string),
        holdings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_handle_reads_one_public_list() {
        // The user's own: both lists unless `list` narrows.
        assert_eq!(lists_read(None, None), (true, true));
        assert_eq!(
            lists_read(None, Some(HoldingList::Collection)),
            (true, false)
        );
        assert_eq!(lists_read(None, Some(HoldingList::Wishlist)), (false, true));
        // A public list: one per call, the collection by default.
        assert_eq!(lists_read(Some("alice-0001"), None), (true, false));
        assert_eq!(
            lists_read(Some("alice-0001"), Some(HoldingList::Wishlist)),
            (false, true)
        );
    }

    #[test]
    fn card_ids_are_bounded_trimmed_and_deduplicated() {
        assert!(card_ids(&[]).is_err());
        let too_many: Vec<String> = (0..=MAX_CARD_IDS).map(|i| format!("c{i}")).collect();
        assert!(card_ids(&too_many).is_err());
        let ids = card_ids(&[" a ".into(), "b".into(), "a".into(), "  ".into()]).expect("valid");
        assert_eq!(ids, ["a", "b"]);
    }

    #[test]
    fn a_list_not_read_is_absent_from_the_answer() {
        let row = CardHoldings {
            card_id: "x".into(),
            collection: Some(Counts::default()),
            wishlist: None,
        };
        let json = serde_json::to_value(&row).expect("serialises");
        assert!(json.get("collection").is_some());
        assert!(json.get("wishlist").is_none());
        let out = GetHoldingsOutput {
            handle: None,
            holdings: vec![],
        };
        assert!(
            serde_json::to_value(&out)
                .expect("json")
                .get("handle")
                .is_none()
        );
    }

    #[test]
    fn the_description_states_the_public_rule() {
        let tool = tool();
        let description = tool.description.as_deref().unwrap_or_default();
        for phrase in ["`handle`", "one list per call", "same not-found"] {
            assert!(description.contains(phrase), "{phrase}");
        }
    }
}
