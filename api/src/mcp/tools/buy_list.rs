//! `get_buy_list`: a shopping list a store's bulk-entry page takes — the wish list's
//! (`GET /api/wishlist/{game}/buy-list`, through [`wishlist_buy_list_for`]) or the decks'
//! shortfall (`GET /api/decks/{game}/needed/buy-list`, through [`needed_buy_list_for`], which
//! reads the same `needed_rows` fold as `get_needed_cards`). A buy list is rows with each
//! printing's TCGplayer product id (`tcgplayer_id`, `null` when TCGplayer doesn't list it);
//! the REST payload carries rows, not store links — the SPA builds those
//! (`web/src/lib/bulkBuy.ts`). An assistant has no SPA, so the tool also builds the one link
//! the app prefills, TCGplayer's Mass Entry, with that file's row format and URL budget
//! ([`mass_entry`]), so the user gets something they can click.
//!
//! Source `binder` is a binder's **gaps to buy** (`GET /api/binders/{game}/{id}/reservations/
//! buy-list`, through [`binder_gaps_buy_list_for`] — `handlers::binders::gaps`' one definition:
//! the reserved gaps minus, in a linked binder, those the collection can fill); it takes the
//! binder's `binder_id` and none of the other sources' arguments. A binder of another user is
//! the core's "binder not found".
//!
//! Source `precon` (issue #762) is one preconstructed deck's missing cards
//! (`GET /api/collection/{game}/buildable/precons/{slug}/buy-list`, through
//! [`buildable_precon_buy_list_for`] — the needed fold with the precon as the demand, the
//! same shortfall `get_needed_cards` lists with `precon`); it takes the precon's slug as
//! `precon` and none of the other sources' arguments.
//!
//! A read, but every REST list is the Analytics per-user class (`ratelimit/per_user.rs`), so
//! the tool charges that class itself ([`rate::BUY_LIST`]) after the argument checks and
//! before any DB work. Bounded: the REST cap (500 card rows, `truncated` beyond it) and pages
//! of at most [`MAX_LIMIT`] rows over that list.

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::handlers::binders::gaps::buy_list::binder_gaps_buy_list_for;
use crate::handlers::collection::buildable_precon_buy_list_for;
use crate::handlers::decks::{NeededParams, needed_buy_list_for};
use crate::handlers::shared::{BuyList, ListParams};
use crate::handlers::wishlist::wishlist_buy_list_for;

use super::binders::resolve_binder_id;
use super::deck_needed::{DemandMode, Matching};
use super::holdings_list::{
    HeldFinish, HeldListOptions, HoldingSort, SortDirection, check_held_params,
};
use super::precons::{MAX_SET_CHARS, MAX_SLUG_CHARS};
use super::search::MAX_FILTER_CHARS;
use super::{
    ToolContext, ToolFailure, check_len, check_range, input_schema, rate, read_only,
    resolve_deck_id, resolve_game, trimmed,
};

pub const NAME: &str = "get_buy_list";
/// Card rows per page when the call names no `limit`.
pub const DEFAULT_LIMIT: u16 = 100;
/// Most card rows one page returns.
pub const MAX_LIMIT: u16 = 200;
/// Highest `page` accepted (the list itself is at most 500 rows).
pub const MAX_PAGE: u32 = 100;

/// TCGplayer's Mass Entry page (`TCGPLAYER_MASS_ENTRY_URL` in `web/src/lib/bulkBuy.ts`).
pub const TCGPLAYER_MASS_ENTRY_URL: &str = "https://www.tcgplayer.com/massentry";
/// The most characters the encoded `?c=` list may run to (`MASS_ENTRY_URL_BUDGET` there):
/// rows past it are left off and counted.
pub const MASS_ENTRY_URL_BUDGET: usize = 7_000;

// Which shopping list — described in the tool's description, not per variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(rename_all = "lowercase")]
pub enum BuyListSource {
    Wishlist,
    Decks,
    Precon,
    Binder,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct GetBuyListInput {
    pub source: BuyListSource,
    /// "precon" (required there): a precon's `slug` (search_precons,
    /// get_buildable_precons).
    #[schemars(length(min = 1, max = 200))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub precon: Option<String>,
    /// "binder" (required there): from list_binders.
    #[schemars(range(min = 1))]
    #[serde(default)]
    #[schemars(with = "i64")]
    pub binder_id: Option<i64>,
    /// "decks": "card" (default; any owned printing covers any printing a deck wants) or
    /// "printing" (the exact printing).
    #[serde(default)]
    #[schemars(with = "Matching")]
    pub mode: Option<Matching>,
    /// "decks": "sum" (default; every deck's copies add up) or "max" (cards move between
    /// decks: only the hungriest deck's copies count — with `deck_id`, that deck on its own).
    #[serde(default)]
    #[schemars(with = "DemandMode")]
    pub demand: Option<DemandMode>,
    /// "decks": only this deck's share of the shortfall.
    #[schemars(range(min = 1))]
    #[serde(default)]
    #[schemars(with = "i64")]
    pub deck_id: Option<i64>,
    /// "wishlist": a search_cards `filter` (e.g. "r:mythic t:dragon").
    #[schemars(length(max = MAX_FILTER_CHARS))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub filter: Option<String>,
    /// "wishlist": a set code, e.g. "dsk".
    #[schemars(length(max = 20))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub set: Option<String>,
    /// "wishlist", with `set`: also its sub-sets (promos, tokens, commander decks).
    #[serde(default)]
    #[schemars(with = "bool")]
    pub include_related: Option<bool>,
    /// "wishlist": as in list_holdings (default "updated", most recently changed first).
    #[serde(default)]
    #[schemars(with = "HoldingSort")]
    pub sort: Option<HoldingSort>,
    /// "wishlist": default name and cmc ascending, the rest highest/newest/rarest first.
    #[serde(default)]
    #[schemars(with = "SortDirection")]
    pub dir: Option<SortDirection>,
    /// "wishlist": which wanted counter `min_copies` / `max_copies` read (default "any");
    /// "regular" or "foil" also keeps only cards wanted in that finish.
    #[serde(default)]
    #[schemars(with = "HeldFinish")]
    pub finish: Option<HeldFinish>,
    /// "wishlist": only cards wanted in at least this many copies (of `finish`).
    #[schemars(range(min = 0))]
    #[serde(default)]
    #[schemars(with = "i32")]
    pub min_copies: Option<i32>,
    /// "wishlist": only cards wanted in at most this many copies (of `finish`).
    #[schemars(range(min = 0))]
    #[serde(default)]
    #[schemars(with = "i32")]
    pub max_copies: Option<i32>,
    /// Default 100.
    #[schemars(range(min = 1, max = 200))]
    #[serde(default)]
    #[schemars(with = "u16")]
    pub limit: Option<u16>,
    #[schemars(range(min = 1, max = 100))]
    #[serde(default)]
    #[schemars(with = "u32")]
    pub page: Option<u32>,
    /// Default "mtg", the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct GetBuyListOutput {
    pub source: BuyListSource,
    /// This page of card rows.
    pub cards: Vec<BuyRow>,
    /// The sealed products to buy (wish list, unfiltered only), on page 1; `[]` elsewhere.
    pub products: Vec<BuyProduct>,
    /// Card rows the list matched, including any past the 500-row cap.
    pub total_cards: u64,
    /// Card rows in the list (at most 500); `page` / `has_more` page through these.
    pub listed_cards: usize,
    /// Sealed products on the list (`0` for decks, or a filtered wish list).
    pub total_products: u64,
    pub page: u32,
    /// Whether a later page has more card rows.
    pub has_more: bool,
    /// Whether the list itself was cut at the cap (500 card rows): `total_cards` says how
    /// many it matched. Narrow a wish list with `filter` or `set` to reach the rest.
    pub truncated: bool,
    /// A TCGplayer Mass Entry link with the whole list (every page) filled in, or `null`
    /// when there is nothing to buy.
    pub tcgplayer_mass_entry: Option<MassEntry>,
}

/// One card printing to buy.
#[derive(Debug, Serialize)]
pub struct BuyRow {
    /// The printing's `card_id` (as search_cards gives it).
    pub card_id: String,
    pub name: String,
    pub set_code: String,
    pub collector_number: String,
    /// Regular copies to buy.
    pub quantity: i32,
    /// Foil copies to buy (always 0 for decks: the shortfall keeps no finish).
    pub foil_quantity: i32,
    /// TCGplayer's product id for the printing; `null` when TCGplayer doesn't list it.
    pub tcgplayer_id: Option<i32>,
}

/// One sealed product to buy.
#[derive(Debug, Serialize)]
pub struct BuyProduct {
    /// The product's id — also its TCGplayer product id.
    pub product_id: String,
    pub name: String,
    pub quantity: i32,
    pub foil_quantity: i32,
}

/// The Mass Entry link, as the app's "Buy all" button builds it.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct MassEntry {
    pub url: String,
    /// Rows the link carries (cards, then sealed products).
    pub rows_sent: usize,
    /// Rows left off because the link would have been too long.
    pub rows_left_off: usize,
    /// Card rows TCGplayer matches by name, set and number (no product id) — it may ask.
    pub rows_by_name: usize,
}

pub fn tool() -> Tool {
    Tool::new(
        NAME,
        format!(
            "A shopping list for a store, by `source`: \"wishlist\" the user's wanted cards \
             (narrowed and ordered as in list_holdings; with no filter, set or copy filter it \
             also lists the wanted sealed products), \"decks\" the cards their decks need \
             beyond their collection (the get_needed_cards shortfall), \"precon\" the cards \
             the precon `precon` is missing from the whole collection (as get_needed_cards \
             with `precon`), \"binder\" the gaps to buy of binder `binder_id` (its reserved \
             pockets the collection can't fill); for decks, a precon and a binder the copies \
             are regular — pick the finish at the store. Each row is a printing with the copies to buy and its \
             `tcgplayer_id` (`null` when TCGplayer doesn't list it). \
             `tcgplayer_mass_entry.url` opens TCGplayer's Mass Entry with the whole list \
             filled in — give the user that link; rows without an id go by name and set, and \
             rows past the link's length limit are counted in `rows_left_off`. The list stops \
             at 500 card rows (`truncated`, `total_cards` exact); `page` / `limit` page \
             through it. {}",
            rate::BUY_LIST.sentence()
        ),
        input_schema::<GetBuyListInput>(),
    )
    .with_title("Get buy list")
    .with_annotations(read_only("Get buy list"))
}

/// What a valid call reads, after the argument checks — no DB work.
#[derive(Debug)]
enum Request {
    Wishlist(ListParams),
    Decks(NeededParams),
    /// A precon's slug, trimmed and bounded.
    Precon(String),
    Binder(i32),
}

fn request(input: &GetBuyListInput) -> Result<(Request, u32, u16), ToolFailure> {
    let limit = check_range("limit", input.limit.unwrap_or(DEFAULT_LIMIT), MAX_LIMIT)?;
    let page = check_range("page", input.page.unwrap_or(1), MAX_PAGE)?;
    let filter = trimmed(input.filter.as_deref());
    let set = trimmed(input.set.as_deref());
    let options = HeldListOptions {
        include_related: input.include_related,
        sort: input.sort,
        dir: input.dir,
        finish: input.finish,
        min_copies: input.min_copies,
        max_copies: input.max_copies,
    };
    if input.precon.is_some() && input.source != BuyListSource::Precon {
        return Err(ToolFailure::new("precon is for source \"precon\""));
    }
    if input.binder_id.is_some() && input.source != BuyListSource::Binder {
        return Err(ToolFailure::new("binder_id is for source \"binder\""));
    }
    let request = match input.source {
        BuyListSource::Wishlist => {
            if input.mode.is_some() || input.demand.is_some() || input.deck_id.is_some() {
                return Err(ToolFailure::new(
                    "mode, demand and deck_id are for source \"decks\"; a wish list takes \
                     filter, set, include_related, sort, dir, finish, min_copies and max_copies",
                ));
            }
            if let Some(filter) = filter {
                check_len("filter", filter, MAX_FILTER_CHARS)?;
            }
            if let Some(set) = set {
                check_len("set", set, MAX_SET_CHARS)?;
            }
            let params = options.apply(ListParams {
                q: filter.map(str::to_string),
                // Set codes are stored lower-case.
                set: set.map(str::to_lowercase),
                ..ListParams::default()
            });
            // The listing's own order / copy-bound checks, before the rate charge.
            check_held_params(&params)?;
            Request::Wishlist(params)
        }
        BuyListSource::Decks => {
            if filter.is_some() || set.is_some() || options.is_given() {
                return Err(ToolFailure::new(
                    "filter, set, include_related, sort, dir, finish, min_copies and \
                     max_copies are for source \"wishlist\"; the decks' list takes mode, \
                     demand and deck_id",
                ));
            }
            Request::Decks(NeededParams {
                mode: input.mode.unwrap_or_default().into(),
                demand: input.demand.unwrap_or_default().into(),
                deck_id: input.deck_id.map(resolve_deck_id).transpose()?,
            })
        }
        BuyListSource::Precon => {
            if input.mode.is_some()
                || input.demand.is_some()
                || input.deck_id.is_some()
                || filter.is_some()
                || set.is_some()
                || options.is_given()
            {
                return Err(ToolFailure::new(
                    "source \"precon\" takes only precon: its missing cards are matched by card \
                     against the whole collection",
                ));
            }
            let slug = trimmed(input.precon.as_deref())
                .ok_or_else(|| ToolFailure::new("source \"precon\" needs precon (a slug)"))?;
            check_len("precon", slug, MAX_SLUG_CHARS)?;
            Request::Precon(slug.to_string())
        }
        BuyListSource::Binder => {
            if input.mode.is_some()
                || input.demand.is_some()
                || input.deck_id.is_some()
                || filter.is_some()
                || set.is_some()
                || options.is_given()
            {
                return Err(ToolFailure::new(
                    "source \"binder\" takes only binder_id: its gaps to buy are the binder's",
                ));
            }
            let binder_id = input
                .binder_id
                .ok_or_else(|| ToolFailure::new("source \"binder\" needs binder_id"))?;
            Request::Binder(resolve_binder_id(binder_id)?)
        }
    };
    Ok((request, page, limit))
}

pub async fn run(
    ctx: &ToolContext<'_>,
    input: GetBuyListInput,
) -> Result<GetBuyListOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let (request, page, limit) = request(&input)?;
    let user_id = ctx.principal.user.id;
    // The deck seal, before the charge: the decks' shortfall folds every deck in, so it is
    // not answered while one of the user's decks is in play against the assistant.
    if matches!(request, Request::Decks(_)) {
        ctx.seal.check_fold(user_id)?;
    }
    // The REST lists' Analytics class, charged before any read.
    rate::BUY_LIST.charge(ctx, NAME).await?;

    let list = match request {
        Request::Wishlist(params) => {
            wishlist_buy_list_for(ctx.state, user_id, &game, &params).await?
        }
        Request::Decks(params) => needed_buy_list_for(ctx.state, user_id, &game, &params).await?,
        Request::Precon(slug) => {
            buildable_precon_buy_list_for(ctx.state, user_id, &game, &slug).await?
        }
        Request::Binder(binder_id) => {
            binder_gaps_buy_list_for(&ctx.state.db, user_id, &game, binder_id).await?
        }
    };
    Ok(project(&game, input.source, list, page, limit))
}

/// Shape the REST list: one page of its card rows, the products on page 1, and the Mass
/// Entry link over the whole list.
fn project(
    game: &str,
    source: BuyListSource,
    list: BuyList,
    page: u32,
    limit: u16,
) -> GetBuyListOutput {
    let tcgplayer_mass_entry = mass_entry(game, &list);
    let listed_cards = list.cards.len();
    let skip = (page as usize - 1).saturating_mul(usize::from(limit));
    let cards: Vec<BuyRow> = list
        .cards
        .into_iter()
        .skip(skip)
        .take(usize::from(limit))
        .map(|row| BuyRow {
            card_id: row.card_id,
            name: row.name,
            set_code: row.set_code,
            collector_number: row.collector_number,
            quantity: row.quantity,
            foil_quantity: row.foil_quantity,
            tcgplayer_id: row.tcgplayer_id,
        })
        .collect();
    let has_more = skip.saturating_add(cards.len()) < listed_cards;
    let products = if page == 1 {
        list.products
            .into_iter()
            .map(|product| BuyProduct {
                product_id: product.product_id,
                name: product.name,
                quantity: product.quantity,
                foil_quantity: product.foil_quantity,
            })
            .collect()
    } else {
        Vec::new()
    };
    GetBuyListOutput {
        source,
        cards,
        products,
        total_cards: list.total_cards,
        listed_cards,
        total_products: list.total_products,
        page,
        has_more,
        truncated: list.truncated,
        tcgplayer_mass_entry,
    }
}

/// TCGplayer's `productline` for a game (`TCGPLAYER_PRODUCT_LINES` in `bulkBuy.ts`).
fn tcgplayer_product_line(game: &str) -> Option<&'static str> {
    match game {
        "mtg" => Some("Magic"),
        _ => None,
    }
}

/// The Mass Entry link `bulkBuy.ts`'s `tcgplayerMassEntryLink` builds: every card row, then
/// every sealed-product row, with copies of both finishes merged (the page picks the
/// finish), each `{qty}-{tcgplayer id}` — or, for a card TCGplayer doesn't list,
/// `{qty} Name [SET] number` — percent-encoded as `encodeURIComponent` does and joined by a
/// literal `||`, up to [`MASS_ENTRY_URL_BUDGET`]. `None` for a list with nothing to buy or a
/// game TCGplayer has no product line for.
fn mass_entry(game: &str, list: &BuyList) -> Option<MassEntry> {
    let product_line = tcgplayer_product_line(game)?;
    let mut rows_by_name = 0;
    let mut rows: Vec<String> = Vec::new();
    for card in &list.cards {
        let copies = card.quantity + card.foil_quantity;
        if copies <= 0 {
            continue;
        }
        rows.push(match card.tcgplayer_id {
            Some(id) => format!("{copies}-{id}"),
            None => {
                rows_by_name += 1;
                format!(
                    "{copies} {} [{}] {}",
                    card.name,
                    card.set_code.to_uppercase(),
                    card.collector_number
                )
            }
        });
    }
    for product in &list.products {
        let copies = product.quantity + product.foil_quantity;
        if copies > 0 {
            rows.push(format!("{copies}-{}", product.product_id));
        }
    }
    if rows.is_empty() {
        return None;
    }
    let mut kept: Vec<String> = Vec::new();
    let mut length = 0;
    for row in &rows {
        let row = encode_uri_component(row);
        let next = length + row.len() + if kept.is_empty() { 0 } else { 2 };
        if next > MASS_ENTRY_URL_BUDGET {
            break;
        }
        length = next;
        kept.push(row);
    }
    Some(MassEntry {
        url: format!(
            "{TCGPLAYER_MASS_ENTRY_URL}?c={}&productline={}",
            kept.join("||"),
            encode_uri_component(product_line)
        ),
        rows_sent: kept.len(),
        rows_left_off: rows.len() - kept.len(),
        rows_by_name,
    })
}

/// JavaScript's `encodeURIComponent`: `A–Z a–z 0–9 - _ . ! ~ * ' ( )` pass, every other UTF-8
/// byte becomes `%XX`. Shared with `get_card`'s store links (`card_detail/stores.rs`).
pub(crate) fn encode_uri_component(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric()
            || matches!(
                byte,
                b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')'
            )
        {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::handlers::shared::{BuyListCard, BuyListProduct, build_buy_list};

    fn card(name: &str, tcgplayer_id: Option<i32>, quantity: i32, foil: i32) -> BuyListCard {
        BuyListCard {
            card_id: format!("id-{name}"),
            name: name.to_string(),
            set_code: "dmb".to_string(),
            collector_number: "7".to_string(),
            quantity,
            foil_quantity: foil,
            tcgplayer_id,
        }
    }

    fn input(source: BuyListSource) -> GetBuyListInput {
        GetBuyListInput {
            source,
            precon: None,
            binder_id: None,
            mode: None,
            demand: None,
            deck_id: None,
            filter: None,
            set: None,
            include_related: None,
            sort: None,
            dir: None,
            finish: None,
            min_copies: None,
            max_copies: None,
            limit: None,
            page: None,
            game: None,
        }
    }

    #[test]
    fn a_wish_list_forwards_the_listings_order_and_wanted_filters() {
        let mut wish = input(BuyListSource::Wishlist);
        wish.set = Some("dsk".to_string());
        wish.include_related = Some(true);
        wish.sort = Some(HoldingSort::Name);
        wish.dir = Some(SortDirection::Asc);
        wish.finish = Some(HeldFinish::Regular);
        wish.min_copies = Some(1);
        wish.max_copies = Some(3);
        match request(&wish) {
            Ok((Request::Wishlist(params), ..)) => {
                assert_eq!(params.include_related, Some(true));
                assert_eq!(params.sort.as_deref(), Some("name"));
                assert_eq!(params.dir.as_deref(), Some("asc"));
                assert_eq!(params.finish.as_deref(), Some("regular"));
                assert_eq!((params.min_copies, params.max_copies), (Some(1), Some(3)));
            }
            other => panic!("{other:?}"),
        }
        // The listing's own copy-bound rules refuse before the charge.
        let mut inverted = input(BuyListSource::Wishlist);
        inverted.min_copies = Some(4);
        inverted.max_copies = Some(1);
        assert!(request(&inverted).is_err());
        // The decks' shortfall takes none of them.
        let mut decks = input(BuyListSource::Decks);
        decks.sort = Some(HoldingSort::Price);
        assert!(request(&decks).is_err());
    }

    #[test]
    fn a_binder_source_takes_only_its_binder_id() {
        let mut call = input(BuyListSource::Binder);
        call.binder_id = Some(7);
        assert!(matches!(
            request(&call),
            Ok((Request::Binder(7), 1, DEFAULT_LIMIT))
        ));
        // Required there, positive, and nothing else beside it.
        assert!(request(&input(BuyListSource::Binder)).is_err());
        let mut zero = input(BuyListSource::Binder);
        zero.binder_id = Some(0);
        assert!(request(&zero).is_err());
        for extra in [
            |c: &mut GetBuyListInput| c.deck_id = Some(1),
            |c: &mut GetBuyListInput| c.mode = Some(Matching::Card),
            |c: &mut GetBuyListInput| c.filter = Some("t:elf".to_string()),
            |c: &mut GetBuyListInput| c.precon = Some("some-slug".to_string()),
            |c: &mut GetBuyListInput| c.sort = Some(HoldingSort::Name),
        ] {
            let mut call = input(BuyListSource::Binder);
            call.binder_id = Some(7);
            extra(&mut call);
            assert!(request(&call).is_err(), "{call:?}");
        }
        // No other source takes a binder_id.
        for source in [
            BuyListSource::Wishlist,
            BuyListSource::Decks,
            BuyListSource::Precon,
        ] {
            let mut call = input(source);
            call.binder_id = Some(7);
            call.precon = (source == BuyListSource::Precon).then(|| "some-slug".to_string());
            let message = request(&call).expect_err("refused").0;
            assert!(message.contains("binder_id is for source"), "{message}");
        }
    }

    #[test]
    fn a_precon_source_takes_its_slug() {
        let mut call = input(BuyListSource::Precon);
        call.precon = Some(" turtle-power-tmc ".to_string());
        assert!(matches!(
            request(&call),
            Ok((Request::Precon(slug), 1, DEFAULT_LIMIT)) if slug == "turtle-power-tmc"
        ));
    }

    #[test]
    fn encoding_matches_encode_uri_component() {
        assert_eq!(encode_uri_component("2-123"), "2-123");
        assert_eq!(
            encode_uri_component("1 Sol Ring [C21] 263"),
            "1%20Sol%20Ring%20%5BC21%5D%20263"
        );
        assert_eq!(
            encode_uri_component("Æther's (x)!*~"),
            "%C3%86ther's%20(x)!*~"
        );
        assert_eq!(encode_uri_component("a/b&c=d||"), "a%2Fb%26c%3Dd%7C%7C");
    }

    #[test]
    fn the_mass_entry_link_is_the_apps() {
        let list = build_buy_list(
            vec![
                card("Sol Ring", Some(123), 1, 1),
                card("Odd Card", None, 2, 0),
                card("Nothing", Some(9), 0, 0),
            ],
            3,
            vec![BuyListProduct {
                product_id: "900001".to_string(),
                name: "Box".to_string(),
                quantity: 1,
                foil_quantity: 0,
            }],
            1,
        );
        let link = mass_entry("mtg", &list).expect("a link");
        assert_eq!(
            link.url,
            "https://www.tcgplayer.com/massentry?c=2-123||2%20Odd%20Card%20%5BDMB%5D%207||\
             1-900001&productline=Magic"
        );
        assert_eq!(
            (link.rows_sent, link.rows_left_off, link.rows_by_name),
            (3, 0, 1)
        );
        // Nothing to buy, or no product line: no link.
        assert_eq!(
            mass_entry("mtg", &build_buy_list(vec![], 0, vec![], 0)),
            None
        );
        assert_eq!(mass_entry("pokemon", &list), None);
    }

    #[test]
    fn rows_past_the_url_budget_are_left_off_and_counted() {
        let cards: Vec<_> = (0..500)
            .map(|i| card(&format!("Card {i:03}"), None, 1, 0))
            .collect();
        let link = mass_entry("mtg", &build_buy_list(cards, 500, vec![], 0)).expect("a link");
        assert_eq!(link.rows_sent + link.rows_left_off, 500);
        assert!(link.rows_left_off > 0);
        let c = link
            .url
            .split_once("?c=")
            .and_then(|(_, rest)| rest.split_once("&productline"))
            .map(|(c, _)| c)
            .expect("c");
        assert!(c.len() <= MASS_ENTRY_URL_BUDGET, "{}", c.len());
    }

    #[test]
    fn the_arguments_fit_their_source() {
        assert!(matches!(
            request(&input(BuyListSource::Wishlist)),
            Ok((Request::Wishlist(_), 1, DEFAULT_LIMIT))
        ));
        let mut wish = input(BuyListSource::Wishlist);
        wish.filter = Some(" t:dragon ".to_string());
        wish.set = Some(" DMB ".to_string());
        match request(&wish) {
            Ok((Request::Wishlist(params), ..)) => {
                assert_eq!(params.q.as_deref(), Some("t:dragon"));
                assert_eq!(params.set.as_deref(), Some("dmb"));
            }
            other => panic!("{other:?}"),
        }
        let mut decks = input(BuyListSource::Decks);
        decks.deck_id = Some(4);
        decks.mode = Some(Matching::Printing);
        decks.demand = Some(DemandMode::Max);
        match request(&decks) {
            Ok((Request::Decks(params), ..)) => {
                assert_eq!(params.deck_id, Some(4));
                assert_eq!(params.demand, crate::handlers::decks::NeedDemand::Max);
            }
            other => panic!("{other:?}"),
        }

        let mut bad = Vec::new();
        let mut wish_deck = input(BuyListSource::Wishlist);
        wish_deck.deck_id = Some(1);
        bad.push(wish_deck);
        let mut wish_demand = input(BuyListSource::Wishlist);
        wish_demand.demand = Some(DemandMode::Max);
        bad.push(wish_demand);
        let mut decks_filter = input(BuyListSource::Decks);
        decks_filter.filter = Some("t:elf".to_string());
        bad.push(decks_filter);
        let mut long = input(BuyListSource::Wishlist);
        long.filter = Some("x".repeat(MAX_FILTER_CHARS + 1));
        bad.push(long);
        let mut zero = input(BuyListSource::Decks);
        zero.deck_id = Some(0);
        bad.push(zero);
        // A precon is its own source and takes nothing else; no other source takes one.
        let mut decks_precon = input(BuyListSource::Decks);
        decks_precon.precon = Some("turtle-power-tmc".to_string());
        bad.push(decks_precon);
        bad.push(input(BuyListSource::Precon));
        let mut blank = input(BuyListSource::Precon);
        blank.precon = Some("  ".to_string());
        bad.push(blank);
        for extra in [
            |c: &mut GetBuyListInput| c.deck_id = Some(1),
            |c: &mut GetBuyListInput| c.demand = Some(DemandMode::Max),
            |c: &mut GetBuyListInput| c.mode = Some(Matching::Card),
            |c: &mut GetBuyListInput| c.set = Some("dsk".to_string()),
            |c: &mut GetBuyListInput| c.sort = Some(HoldingSort::Name),
        ] {
            let mut call = input(BuyListSource::Precon);
            call.precon = Some("turtle-power-tmc".to_string());
            extra(&mut call);
            bad.push(call);
        }
        for (limit, page) in [
            (Some(0), None),
            (Some(201), None),
            (None, Some(0)),
            (None, Some(101)),
        ] {
            let mut window = input(BuyListSource::Decks);
            window.limit = limit;
            window.page = page;
            bad.push(window);
        }
        for input in bad {
            assert!(request(&input).is_err(), "{input:?}");
        }
    }
}
