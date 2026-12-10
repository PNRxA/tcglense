//! The pieces of a deck card tool's answer that every deck-edit tool shares (`move_deck_cards`,
//! `change_deck_card_printings`, the section tools, `create_deck`, `add_deck_to_collection`):
//! the deck after the change ([`DeckRef`]) and one item's outcome ([`DeckCardResult`]).

use sea_orm::ConnectionTrait;
use serde::Serialize;

use crate::entities::deck;
use crate::handlers::decks::deck_header;

use super::super::super::dto::CardLine;
use super::super::decks::DeckSummary;
use super::super::{ToolContext, ToolFailure};

/// The deck a card change applied to, after the change.
#[derive(Debug, Serialize)]
pub struct DeckRef {
    pub deck_id: i32,
    pub name: String,
    /// Copies in the deck (maybeboard excluded) after the change.
    pub card_count: i64,
    /// An absolute link to the deck's page on the site.
    pub url: String,
}

/// One item's outcome. `quantity` / `foil_quantity` are the card's resulting absolute
/// counts **in `section`** (after this change); `section` and both counts are `null` when
/// the item failed (`error`).
#[derive(Debug, Serialize)]
pub struct DeckCardResult {
    pub card_id: String,
    pub card: Option<CardLine>,
    pub section: Option<String>,
    pub quantity: Option<i32>,
    pub foil_quantity: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl DeckCardResult {
    /// A failed item: no section, no counts.
    pub fn failed(card_id: String, card: Option<CardLine>, error: String) -> Self {
        Self {
            card_id,
            card,
            section: None,
            quantity: None,
            foil_quantity: None,
            error: Some(error),
        }
    }
}

/// The per-item error for a card id the catalog does not hold.
pub fn unknown_card(card_id: &str) -> String {
    format!("unknown card_id '{card_id}'; use an id returned by search_cards")
}

/// The deck a change applied to, with its card count after the change.
pub async fn deck_ref(ctx: &ToolContext<'_>, deck: &deck::Model) -> Result<DeckRef, ToolFailure> {
    deck_ref_on(ctx, &ctx.state.db, deck).await
}

/// [`deck_ref`] read on `db` — a preview's transaction, so the count is the would-be one.
pub async fn deck_ref_on<C: ConnectionTrait>(
    ctx: &ToolContext<'_>,
    db: &C,
    deck: &deck::Model,
) -> Result<DeckRef, ToolFailure> {
    let header = DeckSummary::new(ctx.links, deck_header(db, deck).await?);
    Ok(DeckRef {
        deck_id: header.deck_id,
        name: header.name,
        card_count: header.card_count,
        url: header.url,
    })
}
