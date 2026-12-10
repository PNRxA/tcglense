//! The deck "cards needed" endpoint (issue #499): across all of a user's decks for a game,
//! the cards their decks collectively want more copies of than their collection holds — a
//! shopping list for building every deck at once — or, scoped with `?deck_id=` (issue
//! #675), the shopping list for *one* deck: what's still missing to finish it, and what
//! that costs.
//!
//! Two matching modes (see [`NeedMode`]): `card` aggregates by gameplay identity so any
//! printing you own covers any printing a deck wants (the default — "two decks want a
//! Command Tower, you own one, you need one more"); `printing` matches a deck's exact
//! printing against that same printing in the collection, naming the precise printing
//! that's short. Either way, each result carries which of the caller's decks want it.
//!
//! **Scoping never changes the supply.** The demand scan always covers every deck the
//! caller owns and the collection is always compared against that whole demand; a deck
//! filter only decides which shortfalls are *reported* and how much of each is this deck's:
//! `min(what this deck wants, the shortfall across every deck)`. Comparing one deck's demand
//! against the collection on its own would let two decks that share one owned Sol Ring both
//! claim it — and the point of a per-deck list is to be the one you can buy from.
//!
//! **Two demand modes** (see [`NeedDemand`](super::NeedDemand), issue #762), a parameter on this one fold rather
//! than a second fold. `sum` (the default, everything above) adds every deck's demand
//! together: one Sol Ring held and four decks wanting it reads `required 4, owned 1,
//! needed 3`. `max` is for a player who moves cards between decks: a deck's demand for a card
//! is still the sum of its own rows (several sections or printings in one deck add up), but
//! the decks are folded by their **maximum** — unscoped, the shortfall is what the hungriest
//! deck lacks (`required` is that deck's demand); scoped, each deck is judged on its own
//! (`max(0, this deck's demand − owned)`), because the copies move to it. The supply and
//! the matching mode are unchanged. The rule is [`fold::shortfall`], pinned by unit tests.
//!
//! **Money is a citation of the catalog's prices, folded two ways.** `held_usd` prices the
//! shortfall as the decks hold the card — regular copies at `usd`, foil at `usd_foil`, over
//! every printing they run, charged per copy; `cheapest_usd` prices it at the card's
//! cheapest printing anywhere, through the shared cheapest-printing seam
//! (`handlers::shared::cheapest`, which excludes folded foil-★ variants). Both go through
//! the valuation module's cents path, and both are `null` — never `"0.00"` — when nothing
//! relevant is priced, with the totals counting how many entries that is, so a total is
//! always known to be a floor when it is one. **Under `max` the per-copy prices don't
//! change** — `held_usd` is still the decks' own demand valued as held (every deck's
//! unscoped, the scoped deck's scoped) charged per missing copy, and `cheapest_usd` the
//! cheapest printing's price — only the `needed` count they multiply does: which copies are
//! the missing ones is no more knowable when they move between decks, and pricing the
//! hungriest deck's own split instead would make the same card's per-copy price jump with
//! the mode.
//!
//! **Two wires, one fold** (issue #292's follow-up): `GET …/needed` answers the priced
//! `NeededCard` list, and `GET …/needed/buy-list` the same shortfall as `BuyList` rows —
//! each card's `needed` copies with the printing's TCGplayer id, for a store's bulk-entry
//! page — through the shared [`crate::handlers::shared::buy_list`] shaping. Both call
//! [`needed_rows`], so what is short is decided once.
//!
//! Reads only (`AuthUser`), in the no-store private group. A deck card has no `user_id`, so
//! the demand scan is scoped to the deck ids the caller owns for the game (never queried by
//! user directly), and a `deck_id` that isn't one of them is a **404** through the same
//! [`load_deck`] gate every deck route uses; catalog rows gone after a re-import are skipped,
//! exactly as the deck detail read does, and so are maybeboard sections (issue #570) — a
//! card a deck is only considering is not one you need to buy.
//!
//! Directory module, one concern per file: this file holds the routes, their cores and the
//! wire shapers; [`rows`] the fold's orchestration (demand rows into groups, groups against
//! the supply); [`scan`] the reads it shares with the contention read
//! (`super::shared_cards`: the caller's decks, their deck-proper rows, the collection's
//! supply, the identity key); [`fold`] the pure bookkeeping, the shortfall rule, the
//! held-price average and the totals.
//!
//! **A precon can be the demand** (issue #762, part 2): [`precon_shortfall_rows`] runs the
//! same fold — [`rows::group_demand`] then [`rows::shortfall_rows`] — over one preconstructed decklist
//! instead of the caller's decks, so "what is this precon missing from my collection" is the
//! needed list's own answer (same identity rule, same pricing, same `NeededCard` /
//! `BuyList` shaping through [`needed_cards_from`] / [`buy_list_from`]), never a forked copy.

mod fold;
mod rows;
mod scan;

use std::collections::HashMap;

use axum::{Json, extract::State};

use crate::auth::extractor::AuthUser;
use crate::entities::card;
use crate::error::AppError;
use crate::extract::{Path, Query};
use crate::handlers::shared::{
    BuyList, CardResponse, build_buy_list, cap_rows, card_row_from_model, require_game,
};
use crate::state::AppState;

use super::{
    NeedDemand, NeedMode, NeededCard, NeededCardDeck, NeededCards, NeededParams, NeededTotals,
    load_deck,
};
use fold::fold_totals;
use rows::{DemandRow, FoldOptions, group_demand, shortfall_rows};
pub(crate) use scan::{
    Supply, collection_supply, deck_proper_rows, identity_key, owned_decks, representative,
};

/// List cards needed across a game's decks, or for one deck
///
/// `GET /api/decks/{game}/needed` -> every card the caller's decks collectively want more
/// copies of than their collection holds, sorted by name, with what the shortfall costs at
/// the printings the decks hold and at each card's cheapest printing. `mode=card` (default)
/// aggregates across any printing of a gameplay card; `mode=printing` reports the exact
/// missing printing. `deck_id=` scopes the list to one of the caller's decks — its share of
/// the shortfall across every deck, so a copy two decks share is never counted as owned by
/// both. `demand=max` (issue #762) folds the decks by the hungriest instead of the sum —
/// for a player who moves cards between decks. Each entry lists the decks that want the
/// card. Returns `{ data: NeededCard[], deck, totals }`.
#[utoipa::path(
    get,
    path = "/api/decks/{game}/needed",
    tag = "Decks",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("mode" = Option<String>, Query, description = "`card` (default) counts any printing of a gameplay card; `printing` reports the exact missing printing."),
        ("deck_id" = Option<i32>, Query, description = "Scope the list to one of the caller's decks: what *it* still needs — under `demand=sum` its share of the shortfall across every deck. A deck that isn't the caller's is a 404."),
        ("demand" = Option<String>, Query, description = "`sum` (default) adds every deck's demand together; `max` is for moving cards between decks — a deck's demand is the sum of its own rows, folded across decks by the maximum: unscoped, `needed` is what the hungriest deck lacks and `required` is that deck's demand; scoped to a `deck_id`, `required` is the deck's own demand and `needed` is `required − owned` (the deck judged on its own, since copies move). `held_usd`/`cheapest_usd` keep their per-copy price and charge the `max` shortfall."),
    ),
    responses(
        (status = 200, description = "Cards the caller's decks need beyond their collection, by name, with priced totals.", body = NeededCards),
        (status = 401, description = "Missing or invalid API key."),
        (status = 404, description = "Unknown game, or a `deck_id` that isn't one of the caller's decks."),
    ),
)]
pub async fn needed_cards(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(game): Path<String>,
    Query(params): Query<NeededParams>,
) -> Result<Json<NeededCards>, AppError> {
    require_game(&game)?;
    Ok(Json(
        needed_cards_for(&state, user.id, &game, &params).await?,
    ))
}

/// The priced shopping list for `user_id`'s decks of `game` (already validated): the
/// [`needed_rows`] fold shaped as `NeededCard`s, with the totals folded over them. The core
/// behind [`needed_cards`], shared with the MCP `get_needed_cards` tool.
pub(crate) async fn needed_cards_for(
    state: &AppState,
    user_id: i32,
    game: &str,
    params: &NeededParams,
) -> Result<NeededCards, AppError> {
    let NeededResult { deck, rows } = needed_rows(state, user_id, game, params).await?;
    let (data, totals) = needed_cards_from(rows);
    Ok(NeededCards { data, deck, totals })
}

/// Shape shortfall rows as the `NeededCard` wire list and fold its totals — shared by the
/// decks' list and a precon's missing cards (`handlers::collection::buildable`).
pub(crate) fn needed_cards_from(rows: Vec<NeededRow>) -> (Vec<NeededCard>, NeededTotals) {
    let data: Vec<NeededCard> = rows
        .into_iter()
        .map(|row| NeededCard {
            card: CardResponse::from(row.card),
            needed: row.needed,
            required: row.required,
            owned: row.owned,
            decks: row.decks,
            held_usd: row.held_usd,
            cheapest_usd: row.cheapest_usd,
        })
        .collect();
    let totals = fold_totals(&data);
    (data, totals)
}

/// Deck shopping list as bulk-buy rows
///
/// `GET /api/decks/{game}/needed/buy-list` -> the same shortfall `GET /api/decks/{game}/needed`
/// reports — the same `mode`, `deck_id` and `demand`, the same fold, the same maybeboard exclusion —
/// as the rows a store's bulk-entry page takes (issue #292's `BuyList`): each card's `needed`
/// copies as its `quantity`, with the printing's TCGplayer product id. The `card` mode folds
/// by gameplay identity, so a row names the printing the decks want most and carries the
/// whole count as regular copies (`foil_quantity` is always `0` — the fold doesn't keep the
/// finish, and a bulk-entry page picks it). Never any sealed products. Capped at 500 rows,
/// `truncated` + `total_cards` say what was cut.
#[utoipa::path(
    get,
    path = "/api/decks/{game}/needed/buy-list",
    tag = "Decks",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("mode" = Option<String>, Query, description = "`card` (default: any printing you own covers any printing a deck wants) or `printing` (exact printing)"),
        ("deck_id" = Option<i32>, Query, description = "Scope to one of the caller's decks — under `demand=sum` its share of the shortfall across every deck. A deck that isn't the caller's is a 404."),
        ("demand" = Option<String>, Query, description = "`sum` (default) adds every deck's demand together; `max` is for moving cards between decks — a deck's demand is the sum of its own rows, folded across decks by the maximum: unscoped, `needed` is what the hungriest deck lacks and `required` is that deck's demand; scoped to a `deck_id`, `required` is the deck's own demand and `needed` is `required − owned` (the deck judged on its own, since copies move). Each row's `quantity` is that mode's `needed`."),
    ),
    responses(
        (status = 200, description = "The shortfall as bulk-buy rows (at most 500); `products` is always empty.", body = BuyList),
        (status = 401, description = "Missing or invalid API key."),
        (status = 404, description = "Unknown game, or a `deck_id` that isn't the caller's."),
    ),
)]
pub async fn needed_buy_list(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(game): Path<String>,
    Query(params): Query<NeededParams>,
) -> Result<Json<BuyList>, AppError> {
    require_game(&game)?;
    Ok(Json(
        needed_buy_list_for(&state, user.id, &game, &params).await?,
    ))
}

/// The same shortfall as bulk-buy rows, capped at the buy-list row cap: the core behind
/// [`needed_buy_list`], shared with the MCP `get_buy_list` tool. Reads [`needed_rows`], so
/// it can never disagree with [`needed_cards_for`] on what is short.
pub(crate) async fn needed_buy_list_for(
    state: &AppState,
    user_id: i32,
    game: &str,
    params: &NeededParams,
) -> Result<BuyList, AppError> {
    let NeededResult { rows, .. } = needed_rows(state, user_id, game, params).await?;
    Ok(buy_list_from(&rows))
}

/// Shortfall rows as bulk-buy rows — each card's `needed` copies as regular copies, capped at
/// the buy-list row cap, never any sealed products. Shared by the decks' buy list and a
/// precon's (`handlers::collection::buildable`).
pub(crate) fn buy_list_from(rows: &[NeededRow]) -> BuyList {
    let cards = rows
        .iter()
        // `needed` is always positive and bounded by what the list states, which the deck
        // writes cap at the card-quantity ceiling; the saturating cast is belt and braces.
        .map(|row| card_row_from_model(&row.card, i32::try_from(row.needed).unwrap_or(i32::MAX), 0))
        .collect();
    let (cards, total) = cap_rows(cards);
    build_buy_list(cards, total, Vec::new(), 0)
}

/// One shortfall row before it is shaped for a wire: the representative printing's whole
/// catalog row (so a second reader can take a column `NeededCard` doesn't carry — the buy
/// list wants `tcgplayer_id`), the counts, and the money.
pub(crate) struct NeededRow {
    pub card: card::Model,
    pub needed: i64,
    pub required: i64,
    pub owned: i64,
    pub decks: Vec<NeededCardDeck>,
    pub held_usd: Option<String>,
    pub cheapest_usd: Option<String>,
}

/// The shopping-list fold's answer: the scoped deck, if any, and the shortfall rows sorted
/// by card name.
pub(crate) struct NeededResult {
    pub deck: Option<NeededCardDeck>,
    pub rows: Vec<NeededRow>,
}

/// The shopping-list core both `GET …/needed` and `GET …/needed/buy-list` read: the scope
/// gate, the demand scan over every owned deck, the collection supply, the fold and the
/// pricing — stated once, so the two can never disagree on what is short.
pub(crate) async fn needed_rows(
    state: &AppState,
    user_id: i32,
    game: &str,
    params: &NeededParams,
) -> Result<NeededResult, AppError> {
    // The scope, proved first: a deck that isn't the caller's (or is for another game) is
    // a 404 before any work — and before the "no decks" early return below, so a foreign
    // id on an empty account answers exactly as it would on a full one.
    let scope = match params.deck_id {
        Some(deck_id) => Some(load_deck(state, user_id, game, deck_id).await?),
        None => None,
    };
    let scope_ref = scope.as_ref().map(|d| NeededCardDeck {
        id: d.id,
        name: d.name.clone(),
    });

    // The caller's decks for this game — id + name only (id scopes the card scan below;
    // name labels each result's affected decks). A deck card has no user_id, so its
    // demand is only ever reached through these owned deck ids.
    let decks = owned_decks(state, user_id, game).await?;
    if decks.is_empty() {
        return Ok(NeededResult {
            deck: scope_ref,
            rows: Vec::new(),
        });
    }
    let deck_names: HashMap<i32, String> = decks.iter().cloned().collect();
    let deck_ids: Vec<i32> = decks.iter().map(|(id, _)| *id).collect();

    // Every deck-proper card row joined to its catalog row (maybeboards excluded, issue
    // #570 — a shopping list should name what the decks actually run, not everything their
    // owners are still considering). Always every deck, scoped or not: the supply is
    // compared against the whole demand (see the module docs).
    let deck_rows = deck_proper_rows(state, &deck_ids).await?;

    // The caller's collection for the game, summed two ways so either mode has its supply:
    // per printing (internal card id) and per gameplay identity (oracle id, else name).
    let supply = collection_supply(state, user_id, game).await?;

    let scope_id = scope.as_ref().map(|d| d.id);
    let groups = group_demand(
        deck_rows.into_iter().filter_map(|(entry, card)| {
            let card = card?;
            Some(DemandRow {
                source: entry.deck_id,
                in_scope: scope_id == Some(entry.deck_id),
                card,
                regular: i64::from(entry.quantity),
                foil: i64::from(entry.foil_quantity),
            })
        }),
        params.mode,
    );
    let rows = shortfall_rows(
        state,
        game,
        groups,
        &supply,
        FoldOptions {
            mode: params.mode,
            demand: params.demand,
            scoped: scope_id.is_some(),
        },
        &deck_names,
    )
    .await?;

    Ok(NeededResult {
        deck: scope_ref,
        rows,
    })
}

/// The shortfall of **one preconstructed decklist** against `supply` — the caller's whole
/// collection (issue #762, part 2: "what can I build"). The same fold as [`needed_rows`] with
/// the precon as the only demand: `card` mode (any printing, finishes combined), `sum` demand
/// unscoped (one decklist, so `sum` and `max` agree), every entry's `decks` empty (a precon is
/// no deck of the caller's, and its internal id never reaches a wire). The supply is never
/// reduced by what the caller's own decks want: the question is whether the collection holds
/// the list, not whether it can spare it.
///
/// `rows` are the precon's deck-proper rows (`(catalog row, regular copies, foil copies)` —
/// a precon row states one finish, so one of the two is zero), already read by the caller.
pub(crate) async fn precon_shortfall_rows(
    state: &AppState,
    game: &str,
    rows: Vec<(card::Model, i64, i64)>,
    supply: &Supply,
) -> Result<Vec<NeededRow>, AppError> {
    let groups = group_demand(
        rows.into_iter().map(|(card, regular, foil)| DemandRow {
            source: PRECON_SOURCE,
            in_scope: false,
            card,
            regular,
            foil,
        }),
        NeedMode::Card,
    );
    shortfall_rows(
        state,
        game,
        groups,
        supply,
        FoldOptions {
            mode: NeedMode::Card,
            demand: NeedDemand::Sum,
            scoped: false,
        },
        &HashMap::new(),
    )
    .await
}

/// The demand source a precon's rows are folded under: one decklist, never a deck id (it
/// names no deck in `decks`, since no name is looked up for it).
const PRECON_SOURCE: i32 = 0;
