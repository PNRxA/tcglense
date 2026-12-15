//! The trade matcher: the caller's wish list against a friend's **public** collection, both
//! ways, with a trade suggested that is fair on price.
//!
//! - **`receive`** — "they have, you want": the caller's wish list met by the friend's
//!   collection, which must be public (the `/api/u/{handle}/{game}` gate — an unknown handle
//!   and a private collection are the one `404 "collection not found"`).
//! - **`give`** — "you have, they want": the friend's wish list met by the caller's
//!   collection, read only when that wish list is public (its own flag). When it isn't, the
//!   side is `available: false` — never an empty list posing as "nothing matches" — and the
//!   rest still answers. That flag tells no more than the public profile already tells any
//!   visitor (its `wishlists` lists every public wish list of a user whose collection is
//!   public), and the friend's private wish list is never read.
//! - **`suggestion`** — a sub-multiset of each side's priced copies whose totals are as close
//!   as possible while as much value as possible changes hands ([`fair`] states the
//!   objective); `null` when either side has nothing priced. A card matching **both** ways
//!   (we both want it and both hold it — per gameplay identity under `mode=card`, per printing
//!   and finish under `mode=printing`) is a no-op swap: its lines stay in both lists but never
//!   enter the suggestion ([`matching::suggestion_eligibility`]), counted in
//!   `both_ways_left_out`.
//!
//! The matching ([`matching`]) is the needed list's: `mode=card` (default) by gameplay
//! identity, any printing and finish; `mode=printing` the exact printing and finish. Copies
//! offered are `min(wanted, held)`. Prices are per copy at the held finish (`price_usd` /
//! `price_usd_foil`, etched held as foil, USD only); an unpriced line is listed and counted,
//! never valued at $0 and never suggested.
//!
//! A read on `AuthUser` (a read-only key may call it), in the private no-store group and the
//! per-user **Analytics** class (`from_path`'s wish-list `trade/` tail): two whole-holdings
//! reads per direction. Trading with yourself is a `422`. No MCP tool rides it yet.
//!
//! One concern per file: [`reads`] the queries, [`matching`] the pure match, [`fair`] the
//! pure suggestion, [`dto`] the wire; this file the route and the shaping.

mod dto;
mod fair;
mod matching;
mod reads;

use std::collections::HashMap;

use axum::{Json, extract::State};

use crate::auth::extractor::AuthUser;
use crate::entities::card;
use crate::error::AppError;
use crate::extract::{Path, Query};
use crate::handlers::shared::valuation::format_cents;
use crate::handlers::shared::{CardResponse, require_game};
use crate::handlers::sharing::{not_here, resolve_public_user, visibility_state};
use crate::state::AppState;

use dto::{
    TradeFavour, TradeLine, TradeMatches, TradeParams, TradePick, TradePickRow, TradeSide,
    TradeSideTotals, TradeSuggestion,
};
use matching::TradeMode;

use fair::{Item, Pick, suggest};
use matching::{Holding, Line, match_lines, suggestion_eligibility};
use reads::{cards_by_id, collection_holdings, wishlist_holdings};

/// The most lines one side's match list carries; `totals` stay exact past it.
pub(crate) const MAX_TRADE_LINES: usize = 500;

/// Match a trade with a friend
///
/// `GET /api/wishlist/{game}/trade/{handle}` -> the caller's wish list against the friend's
/// public collection (`receive`: they have, you want), the friend's public wish list against
/// the caller's collection (`give`: you have, they want — `available: false` when that wish
/// list isn't public), and a suggested trade whose two USD totals are as close as possible
/// while as much value as possible changes hands. `mode=card` (default) matches any printing
/// and finish of a card; `mode=printing` the exact printing and finish. Unpriced lines are
/// listed and counted, never valued or suggested; a card both of you want and both hold is
/// listed both ways but never suggested (`both_ways_left_out` counts them).
#[utoipa::path(
    get,
    path = "/api/wishlist/{game}/trade/{handle}",
    tag = "Wish list",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("handle" = String, Path, description = "The friend's public handle, e.g. `alice-0001`. Their collection for the game must be public."),
        ("mode" = Option<String>, Query, description = "`card` (default): any printing and either finish of a card meets a want (gameplay identity — oracle id, else name). `printing`: only the exact printing in the exact finish."),
    ),
    responses(
        (status = 200, description = "Both match lists (at most 500 lines a side, exact totals) and the suggested trade (`null` when a side has nothing priced that may be suggested — a card matching both ways never is).", body = TradeMatches),
        (status = 400, description = "An unknown `mode`."),
        (status = 401, description = "Missing or invalid API key."),
        (status = 404, description = "Unknown game, or a handle that is unknown or whose collection for the game isn't public (one body: `collection not found`)."),
        (status = 422, description = "The handle is the caller's own."),
        (status = 429, description = "Over the per-user Analytics rate limit."),
    ),
)]
pub async fn wishlist_trade(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path((game, handle)): Path<(String, String)>,
    Query(params): Query<TradeParams>,
) -> Result<Json<TradeMatches>, AppError> {
    require_game(&game)?;
    Ok(Json(
        trade_matches_for(&state, user.id, &game, &handle, params.mode).await?,
    ))
}

/// The trade between `user_id` and the owner of `handle` for `game` (already validated): the
/// core behind [`wishlist_trade`].
pub(crate) async fn trade_matches_for(
    state: &AppState,
    user_id: i32,
    game: &str,
    handle: &str,
    mode: TradeMode,
) -> Result<TradeMatches, AppError> {
    // The sharing surface's own resolution: an unknown handle is its one 404.
    let friend = resolve_public_user(state, handle).await?;
    if friend.id == user_id {
        return Err(AppError::Validation(
            "you can't trade with yourself".to_string(),
        ));
    }
    // Both flags in one read; a private collection is the unknown handle's 404.
    let visibility = visibility_state(&state.db, friend.id, game).await?;
    if !visibility.is_public {
        return Err(not_here());
    }

    // They have, you want.
    let wants = wishlist_holdings(state, user_id, game).await?;
    let their_haves = if wants.is_empty() {
        Vec::new() // nothing wanted: nothing of theirs to read
    } else {
        collection_holdings(state, friend.id, game).await?
    };
    let receive = match_lines(&wants, &their_haves, mode);

    // You have, they want — only off a public wish list.
    let (my_haves, give) = if visibility.wishlist_is_public {
        let their_wants = wishlist_holdings(state, friend.id, game).await?;
        let my_haves = if their_wants.is_empty() {
            Vec::new()
        } else {
            collection_holdings(state, user_id, game).await?
        };
        let give = match_lines(&their_wants, &my_haves, mode);
        (my_haves, give)
    } else {
        (Vec::new(), Vec::new())
    };

    // A card on both sides (we both want it and both hold it) is a no-op swap: it stays in
    // both lists but never enters the suggestion.
    let eligible = suggestion_eligibility(&receive, &their_haves, &give, &my_haves, mode);
    let suggestion = suggest(
        &items(&receive, &eligible.receive),
        &items(&give, &eligible.give),
    );

    // One catalog read for every printing that reaches the wire.
    let mut ids: Vec<i32> = Vec::new();
    ids.extend(wire_ids(&receive, &their_haves));
    ids.extend(wire_ids(&give, &my_haves));
    if let Some(s) = &suggestion {
        ids.extend(
            s.receive
                .copies
                .iter()
                .map(|(i, _)| their_haves[receive[*i].have].card_id),
        );
        ids.extend(
            s.give
                .copies
                .iter()
                .map(|(i, _)| my_haves[give[*i].have].card_id),
        );
    }
    let cards = cards_by_id(state, ids).await?;

    let suggestion = suggestion.map(|s| {
        let favours = match s.receive.cents.cmp(&s.give.cents) {
            std::cmp::Ordering::Greater => TradeFavour::You,
            std::cmp::Ordering::Less => TradeFavour::Them,
            std::cmp::Ordering::Equal => TradeFavour::Even,
        };
        TradeSuggestion {
            difference_usd: format_cents((s.receive.cents - s.give.cents).abs()),
            favours,
            balanced: s.balanced,
            tolerance_usd: format_cents(s.tolerance_cents),
            resolution_cents: i64::try_from(s.resolution_cents).unwrap_or(i64::MAX),
            receive: pick(&s.receive, &receive, &their_haves, &cards),
            give: pick(&s.give, &give, &my_haves, &cards),
        }
    });

    Ok(TradeMatches {
        handle: crate::auth::username::handle_of(&friend).unwrap_or_else(|| handle.to_string()),
        mode,
        receive: side(true, &receive, &their_haves, &cards),
        give: side(visibility.wishlist_is_public, &give, &my_haves, &cards),
        suggestion,
        both_ways_left_out: eligible.both_ways as i64,
    })
}

/// A side's priced, eligible lines as the suggestion's items.
fn items(lines: &[Line], eligible: &[bool]) -> Vec<Item> {
    lines
        .iter()
        .enumerate()
        .zip(eligible)
        .filter(|(_, ok)| **ok)
        .filter_map(|((line, l), _)| {
            l.unit_cents.map(|cents| Item {
                line,
                cents,
                quantity: l.quantity,
            })
        })
        .collect()
}

/// The card ids of the lines that make the capped wire list.
fn wire_ids<'a>(lines: &'a [Line], haves: &'a [Holding]) -> impl Iterator<Item = i32> + 'a {
    lines
        .iter()
        .take(MAX_TRADE_LINES)
        .map(|line| haves[line.have].card_id)
}

/// The catalog row a line names, as the wire card — `None` only if the row vanished between
/// the reads (a re-import mid-request), when the line is skipped like a deck row whose card
/// is gone.
fn card_of(
    line: &Line,
    haves: &[Holding],
    cards: &HashMap<i32, card::Model>,
) -> Option<CardResponse> {
    cards
        .get(&haves[line.have].card_id)
        .cloned()
        .map(CardResponse::from)
}

/// `cents × quantity`, formatted.
fn line_total(cents: i128, quantity: i64) -> String {
    format_cents(cents * i128::from(quantity))
}

/// One side's wire list (capped) and exact totals.
fn side(
    available: bool,
    lines: &[Line],
    haves: &[Holding],
    cards: &HashMap<i32, card::Model>,
) -> TradeSide {
    let mut totals = TradeSideTotals {
        lines: lines.len() as i64,
        truncated: lines.len() > MAX_TRADE_LINES,
        ..TradeSideTotals::default()
    };
    let mut value: Option<i128> = None;
    for line in lines {
        totals.copies += line.quantity;
        match line.unit_cents {
            Some(cents) => *value.get_or_insert(0) += cents * i128::from(line.quantity),
            None => {
                totals.unpriced_lines += 1;
                totals.unpriced_copies += line.quantity;
            }
        }
    }
    totals.value_usd = value.map(format_cents);
    let data = lines
        .iter()
        .take(MAX_TRADE_LINES)
        .filter_map(|line| {
            Some(TradeLine {
                card: card_of(line, haves, cards)?,
                finish: line.finish,
                quantity: line.quantity,
                held: line.held,
                wanted: line.wanted,
                unit_usd: line.unit_cents.map(format_cents),
                total_usd: line.unit_cents.map(|c| line_total(c, line.quantity)),
            })
        })
        .collect();
    TradeSide {
        available,
        data,
        totals,
    }
}

/// One side of the suggestion as wire rows.
fn pick(
    chosen: &Pick,
    lines: &[Line],
    haves: &[Holding],
    cards: &HashMap<i32, card::Model>,
) -> TradePick {
    let data = chosen
        .copies
        .iter()
        .filter_map(|&(index, quantity)| {
            let line = &lines[index];
            let cents = line.unit_cents?; // every suggested line is priced
            Some(TradePickRow {
                card: card_of(line, haves, cards)?,
                finish: line.finish,
                quantity,
                unit_usd: format_cents(cents),
                total_usd: line_total(cents, quantity),
            })
        })
        .collect();
    TradePick {
        data,
        copies: chosen.copies.iter().map(|(_, n)| n).sum(),
        total_usd: format_cents(chosen.cents),
        capped: chosen.capped,
    }
}
