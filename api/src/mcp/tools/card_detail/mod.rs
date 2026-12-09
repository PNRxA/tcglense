//! `get_card`: one printing in full — rules text, faces, legality, prices (etched included),
//! print facts and links — through the card page's own core
//! ([`crate::handlers::catalog::card_detail`], the `GET /cards/{id}` body), plus the bounded
//! extra sections an `include` names, each from its REST route's core ([`sections`]).
//! Read-only, over the public catalog.
//!
//! Per-printing detail lives on `CardDetailResponse`, never the shared `Card`
//! (`docs/invariants.md` § "Cards: foil folds, etched, the shared DTO"): this tool projects
//! that response, and reads nothing the route does not — except `keywords`, a catalog column
//! no REST DTO carries, taken off the same loaded row (adding it to the wire type would be a
//! REST change). Etched is a price, not a holding: `usd_etched` is reported as a price and
//! the description says the collection tools count an etched copy as foil.
//!
//! The printing's provider ids (`CardDetailResponse`'s, the one DTO that carries them) ride
//! here as `store_ids`, beside `buy_links` — the card page's "Where to buy" deep links,
//! rebuilt server-side as a mirror of `web/src/lib/buyLinks.ts` ([`stores`]). Search rows
//! never carry either.

mod sections;
mod stores;

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use crate::handlers::catalog::card_detail;
use crate::handlers::shared::dto::split_csv;
use crate::handlers::shared::{CardDetailResponse, load_card};

use super::super::dto::Links;
use super::{
    ToolContext, ToolFailure, check_range, input_schema, read_only, required, resolve_game,
};
use sections::{
    ArtTagsOut, CombosOut, OracleTagsOut, PreconsOut, PriceHistoryOut, ProductsOut, RulingOut,
};
use stores::{BuyLink, StoreIds, buy_links, store_ids};

pub use sections::{
    CardSection, MAX_LISTED_COMBOS, MAX_LISTED_PRODUCTS, MAX_PRICE_POINTS, PRECON_PAGE_SIZE,
    PriceRangeArg, newest,
};

pub const NAME: &str = "get_card";
/// Longest `card_id`, in characters.
pub const MAX_ID_CHARS: usize = 200;
/// Highest `precons_page` accepted.
pub const MAX_PRECONS_PAGE: u32 = 1_000;

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct GetCardInput {
    /// The printing's `id`, as returned by search_cards or list_printings (`card_id` in the
    /// other tools).
    #[schemars(length(min = 1, max = 200))]
    pub card_id: String,
    /// Extra sections to add, each bounded: "rulings", "price_history", "combos",
    /// "products", "precons", "art_tags", "oracle_tags". Omit for the card alone.
    #[serde(default)]
    #[schemars(with = "Vec<CardSection>")]
    pub include: Option<Vec<CardSection>>,
    /// With "price_history": the window and resolution — "7d" or "30d" (daily), "1y"
    /// (weekly), "2y" (fortnightly), "3y" (monthly) or "all" (every ~2 months). Default "1y".
    #[serde(default)]
    #[schemars(with = "PriceRangeArg")]
    pub range: Option<PriceRangeArg>,
    /// With "precons": which page of 25 precons (default 1).
    #[schemars(range(min = 1, max = 1000))]
    #[serde(default)]
    #[schemars(with = "u32")]
    pub precons_page: Option<u32>,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

/// One face of a multi-faced card.
#[derive(Debug, Serialize)]
pub struct FaceOut {
    pub name: Option<String>,
    pub mana_cost: Option<String>,
    pub type_line: Option<String>,
    pub oracle_text: Option<String>,
    pub power: Option<String>,
    pub toughness: Option<String>,
    pub loyalty: Option<String>,
}

/// A printing's market prices, decimal strings; `null` = no price.
#[derive(Debug, Serialize)]
pub struct PricesOut {
    /// A regular copy, USD.
    pub usd: Option<String>,
    /// A foil copy, USD.
    pub usd_foil: Option<String>,
    /// An etched-foil copy, USD — a separately priced printing; the collection tools count
    /// an etched copy as foil.
    pub usd_etched: Option<String>,
    /// A regular copy, EUR.
    pub eur: Option<String>,
    /// Magic Online tickets.
    pub tix: Option<String>,
}

/// The printing in full.
#[derive(Debug, Serialize)]
pub struct CardDetailOut {
    /// The printing's external id — the `card_id` every other tool takes.
    pub id: String,
    pub name: String,
    pub set_code: String,
    pub set_name: String,
    pub collector_number: String,
    pub rarity: Option<String>,
    pub lang: String,
    pub released_at: Option<String>,
    pub layout: Option<String>,
    pub mana_cost: Option<String>,
    /// Mana value.
    pub cmc: Option<f64>,
    pub type_line: Option<String>,
    /// The rules text; a multi-faced card's is on its `faces`.
    pub oracle_text: Option<String>,
    pub power: Option<String>,
    pub toughness: Option<String>,
    pub loyalty: Option<String>,
    /// A Battle's printed defense.
    pub defense: Option<String>,
    /// WUBRG letters; `[]` = colourless.
    pub colors: Vec<String>,
    pub color_identity: Vec<String>,
    /// Keyword abilities, e.g. "Flying" (search_keywords explains one).
    pub keywords: Vec<String>,
    /// Colours of mana it can produce.
    pub produced_mana: Vec<String>,
    /// Present for multi-faced cards (each face's own text).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub faces: Vec<FaceOut>,
    /// Format -> "legal" / "not_legal" / "banned" / "restricted"; `null` = no legality data.
    pub legalities: Option<BTreeMap<String, String>>,
    pub prices: PricesOut,
    /// Finishes it exists in: "nonfoil", "foil", "etched".
    pub finishes: Vec<String>,
    pub artist: Option<String>,
    pub flavor_text: Option<String>,
    pub frame_effects: Vec<String>,
    pub border_color: Option<String>,
    pub promo_types: Vec<String>,
    /// On the Reserved List (never reprinted).
    pub reserved: bool,
    pub promo: bool,
    /// Popularity rank on EDHREC (lower is more played); `null` = unranked.
    pub edhrec_rank: Option<i32>,
    /// The Secret Lair drop (or other named group) it belongs to, when its set has them.
    pub drop_name: Option<String>,
    /// An absolute link to the card's image (`null` when it has none).
    pub image_url: Option<String>,
    /// An absolute link to the card's page on the site.
    pub url: String,
    /// The printing's own ids at TCGplayer, Cardmarket, Gatherer, MTGO and Arena (`null` /
    /// `[]` where the provider does not list it).
    pub store_ids: StoreIds,
    /// Where to buy it: each store's page for this exact printing (`exact_printing: true`)
    /// or, where the store's id is unknown, a search for the card's name.
    pub buy_links: Vec<BuyLink>,
}

#[derive(Debug, Serialize)]
pub struct GetCardOutput {
    pub card: CardDetailOut,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rulings: Option<Vec<RulingOut>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub price_history: Option<PriceHistoryOut>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub combos: Option<CombosOut>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub products: Option<ProductsOut>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub precons: Option<PreconsOut>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub art_tags: Option<ArtTagsOut>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub oracle_tags: Option<OracleTagsOut>,
}

pub fn tool() -> Tool {
    Tool::new(
        NAME,
        format!(
            "Read one printing of a card in full, by its `card_id` from search_cards or \
             list_printings: rules text (each face's for a multi-faced card), mana cost, type \
             line, power/toughness/loyalty/defense, colours and colour identity, keywords, \
             rarity, per-format `legalities` (`null` = no legality data), prices (regular, \
             foil, etched — etched is a price only: the collection tools count an etched copy \
             as foil), finishes, artist, release date and links — `buy_links` (TCGplayer, \
             Card Kingdom, Cardmarket, MTG Mate: the exact printing's page where \
             `exact_printing` is true, else a name search) and `store_ids` (the printing's \
             TCGplayer / Cardmarket / Gatherer multiverse / MTGO / Arena ids, `null` where \
             unlisted). `include` adds bounded \
             sections: \"rulings\" (official rulings, oldest first); \"price_history\" (the \
             `range` window, default \"1y\", at most {MAX_PRICE_POINTS} points, oldest \
             first); \"combos\" (Commander Spellbook combos it is a piece of, most-played \
             first, at most {MAX_LISTED_COMBOS} listed with an exact `total`; `available: \
             false` means no combo data on this server — unknown, not \"no combos\"); \
             \"products\" (sealed products it is in, at most {MAX_LISTED_PRODUCTS} with an \
             exact `total`: only `membership: \"contains\"` is guaranteed in every copy — \
             \"booster\" can be pulled from its boosters and \"variable\" may be included, so \
             never describe those as contents); \"precons\" (preconstructed decks with any \
             printing of it, newest first, {PRECON_PAGE_SIZE} a page — `precons_page` for \
             more; get_precon reads one); \"art_tags\" (what its artwork depicts, most \
             specific first; search_art_tags and the art:<slug> filter find others); \
             \"oracle_tags\" (what the card does — its roles, such as ramp or removal — most \
             specific first; search_oracle_tags and the otag:<slug> filter find others). \
             Rulings, combos, precons and oracle tags are about the card, so every printing \
             answers the same."
        ),
        input_schema::<GetCardInput>(),
    )
    .with_title("Get card")
    .with_annotations(read_only("Get card"))
}

/// Project the card page's detail for an assistant: the identity, the text, the prices, the
/// print facts it reads and the store ids + links, not every frame flag.
fn project(
    links: &Links,
    game: &str,
    detail: CardDetailResponse,
    keywords: Vec<String>,
) -> CardDetailOut {
    let store_ids = store_ids(&detail);
    let buy_links = buy_links(game, &detail);
    let card = detail.card;
    let image_url = card.has_image.then(|| links.image(game, &card.id));
    let url = links.card_page(game, &card.id);
    CardDetailOut {
        id: card.id,
        name: card.name,
        set_code: card.set_code,
        set_name: card.set_name,
        collector_number: card.collector_number,
        rarity: card.rarity,
        lang: card.lang,
        released_at: card.released_at,
        layout: card.layout,
        mana_cost: card.mana_cost,
        cmc: card.cmc,
        type_line: card.type_line,
        oracle_text: card.oracle_text,
        power: card.power,
        toughness: card.toughness,
        loyalty: card.loyalty,
        defense: detail.defense,
        colors: card.colors,
        color_identity: card.color_identity,
        keywords,
        produced_mana: detail.produced_mana,
        faces: card
            .faces
            .into_iter()
            .map(|face| FaceOut {
                name: face.name,
                mana_cost: face.mana_cost,
                type_line: face.type_line,
                oracle_text: face.oracle_text,
                power: face.power,
                toughness: face.toughness,
                loyalty: face.loyalty,
            })
            .collect(),
        legalities: card.legalities,
        prices: PricesOut {
            usd: card.prices.usd,
            usd_foil: card.prices.usd_foil,
            usd_etched: card.prices.usd_etched,
            eur: card.prices.eur,
            tix: card.prices.tix,
        },
        finishes: detail.finishes,
        artist: detail.artist,
        flavor_text: detail.flavor_text,
        frame_effects: detail.frame_effects,
        border_color: detail.border_color,
        promo_types: detail.promo_types,
        reserved: detail.reserved,
        promo: detail.promo,
        edhrec_rank: detail.edhrec_rank,
        drop_name: card.drop_name,
        image_url,
        url,
        store_ids,
        buy_links,
    }
}

/// The sections asked for, deduplicated in the order given, with the section-only inputs
/// checked against them (an input for a section not asked for is refused, not ignored).
fn requested(input: &GetCardInput) -> Result<Vec<CardSection>, ToolFailure> {
    let mut wanted: Vec<CardSection> = Vec::new();
    for section in input.include.iter().flatten() {
        if !wanted.contains(section) {
            wanted.push(*section);
        }
    }
    if input.range.is_some() && !wanted.contains(&CardSection::PriceHistory) {
        return Err(ToolFailure::new(
            "`range` applies only with include \"price_history\"",
        ));
    }
    if let Some(page) = input.precons_page {
        if !wanted.contains(&CardSection::Precons) {
            return Err(ToolFailure::new(
                "`precons_page` applies only with include \"precons\"",
            ));
        }
        check_range("precons_page", page, MAX_PRECONS_PAGE)?;
    }
    Ok(wanted)
}

pub async fn run(ctx: &ToolContext<'_>, input: GetCardInput) -> Result<GetCardOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let card_id = required("card_id", &input.card_id, MAX_ID_CHARS)?;
    let wanted = requested(&input)?;

    let card = load_card(ctx.state, &game, card_id).await?;
    let keywords = split_csv(card.keywords.clone());
    // The detail core consumes its row; the sections below read the same row by reference.
    let detail = card_detail(ctx.state, card.clone()).await?;
    let mut out = GetCardOutput {
        card: project(ctx.links, &game, detail, keywords),
        rulings: None,
        price_history: None,
        combos: None,
        products: None,
        precons: None,
        art_tags: None,
        oracle_tags: None,
    };
    for section in wanted {
        match section {
            CardSection::Rulings => out.rulings = Some(sections::rulings(ctx, &game, &card).await?),
            CardSection::PriceHistory => {
                let range = input.range.unwrap_or_default();
                out.price_history = Some(sections::price_history(ctx, &game, &card, range).await?);
            }
            CardSection::Combos => out.combos = Some(sections::combos(ctx, &game, &card).await?),
            CardSection::Products => {
                out.products = Some(sections::products(ctx, &game, &card).await?);
            }
            CardSection::Precons => {
                let page = input.precons_page.unwrap_or(1);
                out.precons = Some(sections::precons(ctx, &game, &card, page).await?);
            }
            CardSection::ArtTags => {
                out.art_tags = Some(sections::art_tags(ctx, &game, &card).await?)
            }
            CardSection::OracleTags => {
                out.oracle_tags = Some(sections::oracle_tags(ctx, &game, &card).await?)
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(include: &[CardSection]) -> GetCardInput {
        GetCardInput {
            card_id: "dummy-dmb-0001".to_string(),
            include: Some(include.to_vec()),
            range: None,
            precons_page: None,
            game: None,
        }
    }

    #[test]
    fn sections_are_deduplicated_in_the_order_given() {
        let wanted = requested(&input(&[
            CardSection::Combos,
            CardSection::Rulings,
            CardSection::Combos,
        ]))
        .expect("valid");
        assert_eq!(wanted, [CardSection::Combos, CardSection::Rulings]);
        let mut none = input(&[]);
        none.include = None;
        assert!(requested(&none).expect("valid").is_empty());
    }

    #[test]
    fn a_section_input_without_its_section_is_refused() {
        let mut ranged = input(&[CardSection::Rulings]);
        ranged.range = Some(PriceRangeArg::Days30);
        assert!(requested(&ranged).unwrap_err().0.contains("price_history"));
        ranged.include = Some(vec![CardSection::PriceHistory]);
        assert!(requested(&ranged).is_ok());

        let mut paged = input(&[]);
        paged.precons_page = Some(2);
        assert!(requested(&paged).unwrap_err().0.contains("\"precons\""));
        paged.include = Some(vec![CardSection::Precons]);
        assert!(requested(&paged).is_ok());
        for bad in [0, MAX_PRECONS_PAGE + 1] {
            paged.precons_page = Some(bad);
            assert!(requested(&paged).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_description_states_every_sections_caveat() {
        let text = tool().description.unwrap_or_default().to_string();
        for phrase in [
            "etched is a price only",
            "`available: false` means no combo data",
            "unknown, not \"no combos\"",
            "only `membership: \"contains\"` is guaranteed in every copy",
            "never describe those as contents",
            "`legalities` (`null` = no legality data)",
        ] {
            assert!(text.contains(phrase), "{phrase}");
        }
    }
}
