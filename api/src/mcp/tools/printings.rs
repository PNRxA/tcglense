//! `list_printings`: every printing of one card — the card itself, then its other
//! printings newest first, a page at a time, through
//! [`crate::handlers::catalog::other_printings_page`]: the `GET /cards/{id}/prints` core's
//! order without its 200-row cap, so a basic land's every printing is reachable.
//! `compact: true` answers `search_cards`' compact rows and `links` templates.

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::handlers::catalog::other_printings_page;
use crate::handlers::shared::{CardResponse, load_card};

use super::super::dto::{CardLinkTemplates, CardRow};
use super::{
    COMPACT_HINT, ToolContext, ToolFailure, check_range, input_schema, read_only, resolve_game,
};

pub const NAME: &str = "list_printings";
/// Printings per page (the card itself counts as the first one of page 1).
pub const PAGE_SIZE: u64 = 60;
/// Highest `page` accepted (60 000 printings — far past any card).
pub const MAX_PAGE: u32 = 1_000;

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct ListPrintingsInput {
    /// The `id` of any printing of the card, as returned by search_cards.
    #[schemars(length(min = 1, max = 200))]
    pub card_id: String,
    /// Which page of 60 printings (1-based, default 1); `has_more` says whether to ask for
    /// the next.
    #[schemars(range(min = 1, max = MAX_PAGE))]
    #[serde(default)]
    #[schemars(with = "u32")]
    pub page: Option<u32>,
    /// `true` for long listings: each card leaves out its links and set name (`image_url`,
    /// `url`, `set_name`) and the answer carries one `links` object of URL templates
    /// instead (put a card's `id` in place of `{id}`). Default false.
    #[serde(default)]
    pub compact: bool,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ListPrintingsOutput {
    /// This page: on page 1 the requested printing first, then the card's other printings,
    /// newest first.
    pub printings: Vec<CardRow>,
    pub page: u32,
    /// How many printings the card has in all (the requested one included).
    pub total: u64,
    /// Whether a later page has more.
    pub has_more: bool,
    /// With `compact: true` only: the card link templates.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub links: Option<CardLinkTemplates>,
}

pub fn tool() -> Tool {
    Tool::new(
        NAME,
        format!(
            "List every printing (set, collector number, prices) of one card, given the `id` \
             of any of its printings, 60 a page: the requested printing comes first, then the \
             others newest first. `total` is how many printings the card has; when \
             `has_more` is true, call again with the next `page` (a basic land has hundreds). \
             Use it when the user names a specific set, artwork or version. One call answers \
             two narrower questions too: the cheapest printing of a card is search_cards with \
             filter '!\"Sol Ring\" unique:prints order:usd direction:asc' and `limit` 1 \
             (`!\"…\"` is the exact name; a foil-only printing sorts by its foil price, an \
             unpriced one last), and the printings of \
             a card the user holds are list_holdings with query '!\"Sol Ring\"'. \
             {COMPACT_HINT} A compact card without an image is marked `no_image: true`."
        ),
        input_schema::<ListPrintingsInput>(),
    )
    .with_title("List printings")
    .with_annotations(read_only("List printings"))
}

/// Where page `page` sits in the other printings: the requested printing is row 0 of the
/// whole list, so page 1 holds it and the first `PAGE_SIZE - 1` others, and page `n` the
/// `PAGE_SIZE` others from `(n - 1) * PAGE_SIZE - 1` on. Returns `(offset, limit)` into the
/// others.
fn others_window(page: u32) -> (u64, u64) {
    let start = (u64::from(page) - 1) * PAGE_SIZE;
    match start {
        0 => (0, PAGE_SIZE - 1),
        _ => (start - 1, PAGE_SIZE),
    }
}

pub async fn run(
    ctx: &ToolContext<'_>,
    input: ListPrintingsInput,
) -> Result<ListPrintingsOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let card_id = input.card_id.trim();
    if card_id.is_empty() {
        return Err(ToolFailure::new("card_id must not be empty"));
    }
    let page = check_range("page", input.page.unwrap_or(1), MAX_PAGE)?;
    let card = load_card(ctx.state, &game, card_id).await?;
    let (offset, limit) = others_window(page);
    let (others, others_total) =
        other_printings_page(ctx.state, &game, &card, offset, limit).await?;

    let mut printings = Vec::with_capacity(others.len() + 1);
    if page == 1 {
        printings.push(CardResponse::from(card));
    }
    printings.extend(others);
    let total = others_total + 1;
    Ok(ListPrintingsOutput {
        printings: printings
            .into_iter()
            .map(|card| ctx.links.row(&game, card, input.compact))
            .collect(),
        page,
        total,
        has_more: u64::from(page) * PAGE_SIZE < total,
        links: input.compact.then(|| ctx.links.card_templates(&game)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_one_holds_the_card_and_later_pages_follow_on() {
        assert_eq!(others_window(1), (0, PAGE_SIZE - 1));
        assert_eq!(others_window(2), (PAGE_SIZE - 1, PAGE_SIZE));
        assert_eq!(others_window(3), (2 * PAGE_SIZE - 1, PAGE_SIZE));
        // Every row of the whole list lands on exactly one page.
        let (offset, limit) = others_window(1);
        assert_eq!(offset + limit, others_window(2).0);
    }

    #[test]
    fn the_page_is_bounded() {
        assert!(check_range("page", 0u32, MAX_PAGE).is_err());
        assert!(check_range("page", MAX_PAGE + 1, MAX_PAGE).is_err());
        let text = tool().description.unwrap_or_default().to_string();
        assert!(text.contains("`has_more`"), "{text}");
        // The two one-call recipes and the compact rule.
        for phrase in [
            "unique:prints order:usd direction:asc",
            "list_holdings with query '!\"Sol Ring\"'",
            "`compact: true`",
        ] {
            assert!(text.contains(phrase), "{phrase}: {text}");
        }
    }
}
