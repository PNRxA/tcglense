//! `get_shared_cards`: the cards the user holds at least once that two or more of their decks
//! run in more copies between them than the collection holds — the REST
//! `GET /api/decks/{game}/shared-cards` read through its core ([`shared_cards_for`]), paged.
//!
//! The REST stances ride along unchanged: the scope is every deck of the game, a list of
//! `deck_ids`, or a `folder_id` (never both — the core's [`SharedScope::from_parts`] refuses);
//! a deck id that is not the user's is `"deck not found"` and a folder that is not theirs
//! `"folder not found"`; maybeboards never count, sideboards do; ownership is by gameplay
//! identity — any printing, regular and foil copies combined.
//!
//! The REST route is in the per-user Analytics class, so the tool charges that class itself
//! ([`rate::SHARED_CARDS`]) after the argument checks and before any DB work. The REST list is
//! unpaged; here it is cut into pages of at most [`MAX_LIMIT`] cards with the exact total and
//! `has_more`, and each card names at most [`MAX_DECK_NAMES`] of its decks (with the exact
//! count).

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::handlers::decks::{MAX_SHARED_DECK_IDS, SharedCard, SharedScope, shared_cards_for};

use super::super::dto::CardLine;
use super::{
    ToolContext, ToolFailure, check_range, input_schema, rate, read_only, resolve_deck_id,
    resolve_folder_id, resolve_game,
};

pub const NAME: &str = "get_shared_cards";
/// Cards per page when the call names no `limit`.
pub const DEFAULT_LIMIT: u8 = 50;
/// Most cards one page returns.
pub const MAX_LIMIT: u8 = 100;
/// Highest `page` accepted.
pub const MAX_PAGE: u32 = 10_000;
/// Most contending decks named per card; `deck_count` is exact.
pub const MAX_DECK_NAMES: usize = 10;

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct GetSharedCardsInput {
    /// Compare only these of the user's decks (`deck_id`s from list_decks; at most 200).
    /// Omit, with no `folder_id`, for every deck. Not with `folder_id`.
    #[schemars(length(min = 1, max = MAX_SHARED_DECK_IDS))]
    #[serde(default)]
    #[schemars(with = "Vec<i64>")]
    pub deck_ids: Option<Vec<i64>>,
    /// Compare only the decks filed in this folder (a `folder_id` from list_deck_folders).
    /// Not with `deck_ids`.
    #[schemars(range(min = 1))]
    #[serde(default)]
    #[schemars(with = "i64")]
    pub folder_id: Option<i64>,
    /// Cards per page (1–100, default 50).
    #[schemars(range(min = 1, max = 100))]
    #[serde(default)]
    #[schemars(with = "u8")]
    pub limit: Option<u8>,
    /// Which page (1-based, default 1); cards are sorted by name.
    #[schemars(range(min = 1, max = 10000))]
    #[serde(default)]
    #[schemars(with = "u32")]
    pub page: Option<u32>,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct GetSharedCardsOutput {
    /// How many of the user's decks were compared, and the folder when `folder_id` chose them.
    pub scope: Scope,
    /// The whole list's size, whatever page this is.
    pub totals: Totals,
    /// This page's cards, by name.
    pub cards: Vec<Shared>,
    pub page: u32,
    /// How many cards are contended in all (`totals.cards`).
    pub total: usize,
    /// Whether a later page has more.
    pub has_more: bool,
}

#[derive(Debug, Serialize)]
pub struct Scope {
    pub deck_count: i64,
    pub folder: Option<FolderRef>,
}

#[derive(Debug, Serialize)]
pub struct FolderRef {
    pub folder_id: i32,
    pub name: String,
}

#[derive(Debug, Serialize)]
pub struct Totals {
    /// Contended cards.
    pub cards: i64,
    /// The copies short across them (the sum of `short_by`).
    pub copies_short: i64,
}

/// One held card the decks contend for.
#[derive(Debug, Serialize)]
pub struct Shared {
    /// A printing the decks run (the one they run most).
    pub card: CardLine,
    /// Copies the collection holds — any printing, regular and foil together (at least 1).
    pub owned: i64,
    /// Copies the compared decks run between them.
    pub required: i64,
    /// `required − owned`: copies that can't be in every deck at once.
    pub short_by: i64,
    /// Up to 10 of the decks running it, with their copies.
    pub decks: Vec<ContendingDeck>,
    /// How many of the compared decks run it (always 2 or more).
    pub deck_count: usize,
}

#[derive(Debug, Serialize)]
pub struct ContendingDeck {
    pub deck_id: i32,
    pub name: String,
    /// Copies this deck runs (any printing, regular and foil, maybeboards excluded).
    pub quantity: i64,
}

pub fn tool() -> Tool {
    Tool::new(
        NAME,
        format!(
            "The cards the user already owns that two or more of their decks run in more \
             copies between them than the collection holds — what must move between decks \
             (\"I own one Mana Crypt and it's in four decks\", or with `deck_ids` / \
             `folder_id`: \"can I bring these decks to game night without proxies?\"). \
             Compares every deck by default, or only the `deck_ids` (from list_decks) or the \
             decks in one `folder_id` (from list_deck_folders) — not both. Ownership counts \
             any printing, regular and foil copies together (never an exact printing or \
             finish); maybeboards don't count, sideboards do. Each card gives `owned`, \
             `required` (the decks' copies between them), `short_by` and the decks running it \
             with their copies. A card the user owns none of is not here: get_needed_cards \
             lists what to buy (its demand \"max\" counts only the hungriest deck). Sorted by \
             name, up to 100 cards a page with the exact `total` and `has_more`. {}",
            rate::SHARED_CARDS.sentence()
        ),
        input_schema::<GetSharedCardsInput>(),
    )
    .with_title("Get shared cards")
    .with_annotations(read_only("Get shared cards"))
}

/// The validated call, after the argument checks — no DB work: `(scope, page, limit)`.
fn request(input: &GetSharedCardsInput) -> Result<(SharedScope, u32, u8), ToolFailure> {
    let limit = check_range("limit", input.limit.unwrap_or(DEFAULT_LIMIT), MAX_LIMIT)?;
    let page = check_range("page", input.page.unwrap_or(1), MAX_PAGE)?;
    let deck_ids = input
        .deck_ids
        .as_ref()
        .map(|ids| {
            ids.iter()
                .map(|id| resolve_deck_id(*id))
                .collect::<Result<Vec<i32>, _>>()
        })
        .transpose()?;
    let folder_id = input.folder_id.map(resolve_folder_id).transpose()?;
    // The REST scope's own rules: one filter at most, a non-empty, capped deck list.
    let scope = SharedScope::from_parts(deck_ids, folder_id)?;
    Ok((scope, page, limit))
}

pub async fn run(
    ctx: &ToolContext<'_>,
    input: GetSharedCardsInput,
) -> Result<GetSharedCardsOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let (scope, page, limit) = request(&input)?;
    // The deck seal, before the charge: named `deck_ids` were checked by the dispatch; every
    // deck or a folder's decks would fold in a deck in play against the assistant.
    if input.deck_ids.is_none() {
        ctx.seal.check_fold(ctx.principal.user.id)?;
    }
    // The REST route's Analytics class, charged before any read.
    rate::SHARED_CARDS.charge(ctx, NAME).await?;
    let list = shared_cards_for(ctx.state, ctx.principal.user.id, &game, &scope).await?;

    let total = list.data.len();
    let skip = (page as usize - 1).saturating_mul(usize::from(limit));
    let cards: Vec<Shared> = list
        .data
        .into_iter()
        .skip(skip)
        .take(usize::from(limit))
        .map(shared)
        .collect();
    let has_more = skip.saturating_add(cards.len()) < total;
    Ok(GetSharedCardsOutput {
        scope: Scope {
            deck_count: list.deck_count,
            folder: list.folder.map(|folder| FolderRef {
                folder_id: folder.id,
                name: folder.name,
            }),
        },
        totals: Totals {
            cards: list.totals.cards,
            copies_short: list.totals.copies_short,
        },
        cards,
        page,
        total,
        has_more,
    })
}

fn shared(card: SharedCard) -> Shared {
    let deck_count = card.decks.len();
    Shared {
        card: CardLine::from(card.card),
        owned: card.owned,
        required: card.required,
        short_by: card.short_by,
        decks: card
            .decks
            .into_iter()
            .take(MAX_DECK_NAMES)
            .map(|deck| ContendingDeck {
                deck_id: deck.id,
                name: deck.name,
                quantity: deck.quantity,
            })
            .collect(),
        deck_count,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input() -> GetSharedCardsInput {
        GetSharedCardsInput {
            deck_ids: None,
            folder_id: None,
            limit: None,
            page: None,
            game: None,
        }
    }

    #[test]
    fn the_arguments_name_one_scope_and_a_bounded_page() {
        assert!(matches!(
            request(&input()),
            Ok((SharedScope::All, 1, DEFAULT_LIMIT))
        ));
        let mut decks = input();
        decks.deck_ids = Some(vec![4, 2, 4]);
        decks.limit = Some(100);
        decks.page = Some(3);
        match request(&decks) {
            Ok((SharedScope::Decks(ids), 3, 100)) => assert_eq!(ids, [4, 2]),
            other => panic!("{other:?}"),
        }
        let mut folder = input();
        folder.folder_id = Some(7);
        assert!(matches!(request(&folder), Ok((SharedScope::Folder(7), ..))));

        let mut bad = Vec::new();
        let mut both = input();
        both.deck_ids = Some(vec![1]);
        both.folder_id = Some(1);
        bad.push(both);
        let mut empty = input();
        empty.deck_ids = Some(Vec::new());
        bad.push(empty);
        let mut zero = input();
        zero.deck_ids = Some(vec![1, 0]);
        bad.push(zero);
        let mut too_many = input();
        too_many.deck_ids = Some((1..=MAX_SHARED_DECK_IDS as i64 + 1).collect());
        bad.push(too_many);
        let mut zero_folder = input();
        zero_folder.folder_id = Some(0);
        bad.push(zero_folder);
        for (limit, page) in [
            (Some(0), None),
            (Some(101), None),
            (None, Some(0)),
            (None, Some(10_001)),
        ] {
            let mut window = input();
            window.limit = limit;
            window.page = page;
            bad.push(window);
        }
        for input in bad {
            assert!(request(&input).is_err(), "{input:?}");
        }
    }
}
