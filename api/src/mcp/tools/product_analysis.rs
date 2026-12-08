//! `get_product_analysis`: one of a sealed product's numeric reads per call, through the
//! product page's own cores — `/prices` ([`product_price_history`]), `/ev`
//! ([`product_expected_value`]), `/open` ([`product_opening`]) and `/containers`
//! ([`product_container_list`]). Read-only, over the public catalog: these routes are the
//! per-IP public-catalog class on REST, with no stricter per-user class, so nothing is
//! charged in-tool (the MCP endpoint's own per-IP and General limits apply).
//!
//! The sealed wording rule (`docs/invariants.md` § "Sealed products and booster odds")
//! governs every number here: none is a count of a copy's physical cards. The only per-pack
//! numbers are the expected value's — an average over many openings at today's prices —
//! and the opening's, which is **one** seeded simulation; both carry the core's own
//! server-generated `caveats` and this tool's `note`, which say so. A product with no
//! booster data has no expected value: that is an answer (`available: false` and the
//! reason), never a not-found. The opening keeps the core's bounds (36 packs / 1200 cards,
//! refused before anything is drawn).

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::handlers::catalog::{
    MAX_CARDS_PER_OPENING, MAX_PACKS_PER_OPENING, PackCardOdds, product_container_list,
    product_expected_value, product_opening, product_price_history,
};
use crate::handlers::shared::{load_product, product_response, set_name_map};

use super::card_detail::PriceRangeArg;
use super::card_detail::newest;
use super::products::ProductSummary;
use super::{ToolContext, ToolFailure, input_schema, read_only, required, resolve_game};

pub const NAME: &str = "get_product_analysis";
/// Longest `product_id`, in characters.
pub const MAX_ID_CHARS: usize = 200;
/// Most price points returned — the newest kept.
pub const MAX_PRICE_POINTS: usize = 120;
/// Most containing products listed (`total` is exact).
pub const MAX_LISTED_CONTAINERS: usize = 50;
/// Most cards listed in each `top` list of the expected value.
pub const MAX_TOP: usize = 10;

/// What every expected value means.
pub const EV_NOTE: &str = "An average over many openings at today's market prices — not \
     what any one copy or pack holds or is worth, and not a prediction. `cards_per_pack` and \
     a slot's `picks` are expectations per pack, `one_in` is \"one in N packs, on average\"; \
     no number here counts the cards in a copy. Show the `caveats`.";
/// What every simulated opening means.
pub const OPEN_NOTE: &str = "One simulated opening, rolled from the product's booster \
     sheets with `seed` — not the contents of a real copy and not what a copy is worth on \
     average (kind \"expected_value\" is that). Pass the same `seed` to replay it. Show the \
     `caveats`.";
/// Why a product has no expected value.
pub const NO_EV: &str = "No expected value is available for this product: the catalog has no \
     booster data for it (it may open no boosters, as a deck does, or its packs may be a \
     randomised choice with no defined expected value).";
/// What a price history is of.
pub const PRICE_NOTE: &str = "Market prices of one sealed copy of the product, USD.";
/// What the containers list means.
pub const CONTAINERS_NOTE: &str = "Sealed products whose own composition directly includes \
     this product, with how many of it each holds.";

/// Which analysis `get_product_analysis` runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars", inline)]
#[serde(rename_all = "snake_case")]
pub enum ProductAnalysisKind {
    /// The product's price history over `range`.
    PriceHistory,
    /// What a copy is worth on average from its boosters, at today's prices.
    ExpectedValue,
    /// One seeded simulated opening of its boosters.
    Open,
    /// The sealed products that contain this one.
    Containers,
}

impl ProductAnalysisKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::PriceHistory => "price_history",
            Self::ExpectedValue => "expected_value",
            Self::Open => "open",
            Self::Containers => "containers",
        }
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct GetProductAnalysisInput {
    /// The product's `id`, as returned by search_products.
    #[schemars(length(min = 1, max = 200))]
    pub product_id: String,
    /// Which analysis to run.
    pub kind: ProductAnalysisKind,
    /// kind "price_history" only: "7d" or "30d" (daily), "1y" (weekly), "2y" (fortnightly),
    /// "3y" (monthly) or "all" (every ~2 months). Default "1y".
    #[serde(default)]
    #[schemars(with = "PriceRangeArg")]
    pub range: Option<PriceRangeArg>,
    /// kind "open" only: the roll seed (0–4294967295). Omit for a random one; the result
    /// echoes it so the same opening can be replayed.
    #[schemars(range(min = 0, max = 4_294_967_295_i64))]
    #[serde(default)]
    #[schemars(with = "i64")]
    pub seed: Option<i64>,
    /// kind "open" only: how many copies to open (default 1). At most 36 packs and 1200
    /// cards in all.
    #[schemars(range(min = 1, max = 36))]
    #[serde(default)]
    #[schemars(with = "u32")]
    pub copies: Option<u32>,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct GetProductAnalysisOutput {
    pub product: ProductSummary,
    pub kind: ProductAnalysisKind,
    #[serde(flatten)]
    pub result: AnalysisResult,
    /// What the numbers mean — read it before describing them.
    pub note: &'static str,
}

/// One result per kind, under the kind's name.
#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AnalysisResult {
    PriceHistory(PriceHistoryOut),
    ExpectedValue(ExpectedValueOut),
    Open(OpeningOut),
    Containers(ContainersOut),
}

#[derive(Debug, Serialize)]
pub struct PriceHistoryOut {
    pub range: PriceRangeArg,
    /// Oldest first; USD decimal strings, `null` = no price that day.
    pub points: Vec<ProductPricePointOut>,
    /// Whether older points were dropped to stay within the cap.
    pub truncated: bool,
}

#[derive(Debug, Serialize)]
pub struct ProductPricePointOut {
    pub date: String,
    pub usd: Option<String>,
    pub usd_foil: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ExpectedValueOut {
    /// `false` = no booster data, so no expected value (`reason` says why) — not zero.
    pub available: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<&'static str>,
    /// Per copy, on average, USD; `null` when unavailable.
    pub ev_usd_per_copy: Option<String>,
    /// Every booster one copy opens.
    pub packs: Vec<PackEvOut>,
    /// The biggest expected contributors to one copy (`contribution_usd` per copy; the odds
    /// stay per pack).
    pub top: Vec<OddsOut>,
    /// Server-generated qualifications. Show them.
    pub caveats: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct PackEvOut {
    pub set_code: String,
    pub booster_code: String,
    pub name: Option<String>,
    /// How many of this pack one copy opens.
    pub packs_per_copy: u32,
    /// An expectation over the pack's variants — never a count of a real pack's cards.
    pub expected_cards_per_pack: f64,
    /// Per pack, on average, USD.
    pub ev_usd_per_pack: String,
    /// 0–1: the share of expected picks that fall on a priced card (the rest count as $0).
    pub priced_share: f64,
    pub slots: Vec<SlotOut>,
    /// The pack's biggest expected contributors (per pack).
    pub top: Vec<OddsOut>,
}

#[derive(Debug, Serialize)]
pub struct SlotOut {
    /// Upstream's sheet name ("common", "rareMythic", "foil", …).
    pub sheet: String,
    pub foil: bool,
    /// Cards this sheet adds to an average pack (an expectation).
    pub expected_picks: f64,
    /// USD this sheet adds to an average pack.
    pub ev_usd: String,
    /// Distinct cards the catalog holds on this sheet (a pool, not a count of pulls).
    pub distinct_cards: u32,
    pub priced_share: f64,
}

#[derive(Debug, Serialize)]
pub struct OddsOut {
    /// The printing's `card_id`.
    pub card_id: String,
    pub name: String,
    pub set_code: String,
    pub collector_number: String,
    /// Pulled foil (its sheet is foil; that is the price used).
    pub foil: bool,
    pub sheet: String,
    /// Expected copies in one pack (a with-replacement approximation).
    pub expected_per_pack: f64,
    /// "One in N packs, on average".
    pub one_in: f64,
    /// `null` = no market price (counted as $0).
    pub price_usd: Option<String>,
    pub contribution_usd: String,
}

#[derive(Debug, Serialize)]
pub struct OpeningOut {
    /// The seed this opening was rolled with — pass it again to replay it.
    pub seed: u32,
    pub copies: u32,
    /// Every pack, in opening order.
    pub packs: Vec<OpenedPackOut>,
    /// What this one run dealt, USD (unpriced cards count as $0).
    pub value_usd: String,
    pub priced_count: u32,
    pub unpriced_count: u32,
    /// Server-generated qualifications. Show them.
    pub caveats: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct OpenedPackOut {
    pub set_code: String,
    pub booster_code: String,
    pub name: Option<String>,
    /// The cards this simulated pack dealt, slot by slot.
    pub cards: Vec<OpenedCardOut>,
    pub value_usd: String,
}

#[derive(Debug, Serialize)]
pub struct OpenedCardOut {
    /// The printing's `card_id`.
    pub card_id: String,
    pub name: String,
    pub set_code: String,
    pub collector_number: String,
    pub foil: bool,
    pub sheet: String,
    /// `null` = no market price.
    pub price_usd: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ContainersOut {
    /// By name.
    pub containers: Vec<ContainerOut>,
    /// Containing products (exact).
    pub total: usize,
    pub truncated: bool,
}

#[derive(Debug, Serialize)]
pub struct ContainerOut {
    #[serde(flatten)]
    pub product: ProductSummary,
    /// How many of the requested product it directly holds (pieces, not cards).
    pub quantity: u32,
}

pub fn tool() -> Tool {
    Tool::new(
        NAME,
        format!(
            "Analyse one sealed product (`product_id` from search_products); `kind` picks the \
             analysis. \"price_history\": the market price of one sealed copy over `range` \
             (default \"1y\"), oldest first, at most {MAX_PRICE_POINTS} points. \
             \"expected_value\": what one copy is worth on average from its boosters at \
             today's prices, per pack and per sheet, with the most valuable pulls and their \
             odds — an average over many openings, never what a copy holds or a prediction; \
             `available: false` means the product has no booster data (a deck opens none), \
             which is not an error and not zero. \"open\": ONE simulated opening of `copies` \
             copies (default 1) rolled from the booster sheets with `seed` (random when \
             omitted; the result echoes it to replay) — describe it as one simulation, never \
             as the contents of a copy; more than {MAX_PACKS_PER_OPENING} packs or \
             {MAX_CARDS_PER_OPENING} cards is refused before anything is drawn. \
             \"containers\": the sealed products that directly contain this one (a booster \
             box or bundle for a pack), with how many each holds. No number here is a count \
             of the cards in a copy: an expected card count is per pack, on average. Show the \
             result's `caveats` and `note`. get_product reads what is in the box."
        ),
        input_schema::<GetProductAnalysisInput>(),
    )
    .with_title("Analyse product")
    .with_annotations(read_only("Analyse product"))
}

/// The kind-specific inputs, validated against the kind (an input for another kind is
/// refused rather than ignored).
fn kind_inputs(input: &GetProductAnalysisInput) -> Result<(Option<u32>, u32), ToolFailure> {
    let open_only = input.seed.is_some() || input.copies.is_some();
    if open_only && input.kind != ProductAnalysisKind::Open {
        return Err(ToolFailure::new(format!(
            "`seed` and `copies` apply only to kind \"open\", not \"{}\"",
            input.kind.as_str()
        )));
    }
    if input.range.is_some() && input.kind != ProductAnalysisKind::PriceHistory {
        return Err(ToolFailure::new(format!(
            "`range` applies only to kind \"price_history\", not \"{}\"",
            input.kind.as_str()
        )));
    }
    let seed = input
        .seed
        .map(|seed| {
            u32::try_from(seed)
                .map_err(|_| ToolFailure::new("seed must be between 0 and 4294967295"))
        })
        .transpose()?;
    let copies = input.copies.unwrap_or(1);
    if !(1..=MAX_PACKS_PER_OPENING).contains(&copies) {
        return Err(ToolFailure::new(format!(
            "copies must be between 1 and {MAX_PACKS_PER_OPENING}"
        )));
    }
    Ok((seed, copies))
}

fn odds(entry: PackCardOdds) -> OddsOut {
    OddsOut {
        card_id: entry.card.id,
        name: entry.card.name,
        set_code: entry.card.set_code,
        collector_number: entry.card.collector_number,
        foil: entry.foil,
        sheet: entry.sheet,
        expected_per_pack: entry.expected_per_pack,
        one_in: entry.one_in,
        price_usd: entry.price_usd,
        contribution_usd: entry.contribution_usd,
    }
}

pub async fn run(
    ctx: &ToolContext<'_>,
    input: GetProductAnalysisInput,
) -> Result<GetProductAnalysisOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let product_id = required("product_id", &input.product_id, MAX_ID_CHARS)?;
    let (seed, copies) = kind_inputs(&input)?;

    let product = load_product(ctx.state, &game, product_id).await?;
    let (result, note) = match input.kind {
        ProductAnalysisKind::PriceHistory => {
            let range = input.range.unwrap_or_default();
            let series =
                product_price_history(ctx.state, &game, &product, Some(range.token())).await?;
            let (points, truncated) = newest(series, MAX_PRICE_POINTS);
            let out = PriceHistoryOut {
                range,
                points: points
                    .into_iter()
                    .map(|point| ProductPricePointOut {
                        date: point.date,
                        usd: point.usd,
                        usd_foil: point.usd_foil,
                    })
                    .collect(),
                truncated,
            };
            (AnalysisResult::PriceHistory(out), PRICE_NOTE)
        }
        ProductAnalysisKind::ExpectedValue => {
            let out = match product_expected_value(ctx.state, &game, &product).await? {
                None => ExpectedValueOut {
                    available: false,
                    reason: Some(NO_EV),
                    ev_usd_per_copy: None,
                    packs: Vec::new(),
                    top: Vec::new(),
                    caveats: Vec::new(),
                },
                Some(ev) => ExpectedValueOut {
                    available: true,
                    reason: None,
                    ev_usd_per_copy: Some(ev.ev_usd),
                    packs: ev
                        .packs
                        .into_iter()
                        .map(|pack| PackEvOut {
                            set_code: pack.set_code,
                            booster_code: pack.booster_code,
                            name: pack.name,
                            packs_per_copy: pack.quantity,
                            expected_cards_per_pack: pack.cards_per_pack,
                            ev_usd_per_pack: pack.ev_usd,
                            priced_share: pack.priced_share,
                            slots: pack
                                .slots
                                .into_iter()
                                .map(|slot| SlotOut {
                                    sheet: slot.sheet,
                                    foil: slot.foil,
                                    expected_picks: slot.picks,
                                    ev_usd: slot.ev_usd,
                                    distinct_cards: slot.card_count,
                                    priced_share: slot.priced_share,
                                })
                                .collect(),
                            top: pack.top.into_iter().take(MAX_TOP).map(odds).collect(),
                        })
                        .collect(),
                    top: ev.top.into_iter().take(MAX_TOP).map(odds).collect(),
                    caveats: ev.caveats,
                },
            };
            (AnalysisResult::ExpectedValue(out), EV_NOTE)
        }
        ProductAnalysisKind::Open => {
            let seed = seed.unwrap_or_else(rand::random::<u32>);
            let opening = product_opening(ctx.state, &game, &product, seed, copies).await?;
            let out = OpeningOut {
                seed: opening.seed,
                copies: opening.copies,
                packs: opening
                    .packs
                    .into_iter()
                    .map(|pack| OpenedPackOut {
                        set_code: pack.set_code,
                        booster_code: pack.booster_code,
                        name: pack.name,
                        cards: pack
                            .cards
                            .into_iter()
                            .map(|dealt| OpenedCardOut {
                                card_id: dealt.card.id,
                                name: dealt.card.name,
                                set_code: dealt.card.set_code,
                                collector_number: dealt.card.collector_number,
                                foil: dealt.foil,
                                sheet: dealt.sheet,
                                price_usd: dealt.price_usd,
                            })
                            .collect(),
                        value_usd: pack.value_usd,
                    })
                    .collect(),
                value_usd: opening.value_usd,
                priced_count: opening.priced_count,
                unpriced_count: opening.unpriced_count,
                caveats: opening.caveats,
            };
            (AnalysisResult::Open(out), OPEN_NOTE)
        }
        ProductAnalysisKind::Containers => {
            let found = product_container_list(ctx.state, &game, &product).await?;
            let total = found.len();
            let out = ContainersOut {
                containers: found
                    .into_iter()
                    .take(MAX_LISTED_CONTAINERS)
                    .map(|container| ContainerOut {
                        product: ProductSummary::new(ctx.links, &game, container.product),
                        quantity: container.quantity,
                    })
                    .collect(),
                total,
                truncated: total > MAX_LISTED_CONTAINERS,
            };
            (AnalysisResult::Containers(out), CONTAINERS_NOTE)
        }
    };

    let names = set_name_map(ctx.state, &game).await?;
    Ok(GetProductAnalysisOutput {
        product: ProductSummary::new(ctx.links, &game, product_response(product, &names)),
        kind: input.kind,
        result,
        note,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(kind: ProductAnalysisKind) -> GetProductAnalysisInput {
        GetProductAnalysisInput {
            product_id: "900002".to_string(),
            kind,
            range: None,
            seed: None,
            copies: None,
            game: None,
        }
    }

    #[test]
    fn kind_only_inputs_are_refused_for_another_kind() {
        let mut seeded = input(ProductAnalysisKind::ExpectedValue);
        seeded.seed = Some(1);
        assert!(
            kind_inputs(&seeded)
                .unwrap_err()
                .0
                .contains("only to kind \"open\"")
        );
        let mut ranged = input(ProductAnalysisKind::Open);
        ranged.range = Some(PriceRangeArg::Days30);
        assert!(
            kind_inputs(&ranged)
                .unwrap_err()
                .0
                .contains("price_history")
        );

        let mut open = input(ProductAnalysisKind::Open);
        open.seed = Some(4_294_967_295);
        open.copies = Some(2);
        assert_eq!(kind_inputs(&open).ok(), Some((Some(u32::MAX), 2)));
        for bad in [-1, 4_294_967_296] {
            open.seed = Some(bad);
            assert!(kind_inputs(&open).is_err(), "{bad}");
        }
        open.seed = None;
        for bad in [0, 37] {
            open.copies = Some(bad);
            assert!(kind_inputs(&open).is_err(), "{bad}");
        }
        assert_eq!(
            kind_inputs(&input(ProductAnalysisKind::Containers)).ok(),
            Some((None, 1))
        );
    }

    #[test]
    fn the_notes_keep_the_sealed_wording_rule() {
        assert!(EV_NOTE.contains("not what any one copy or pack holds"));
        assert!(EV_NOTE.contains("no number here counts the cards in a copy"));
        assert!(OPEN_NOTE.starts_with("One simulated opening"));
        assert!(OPEN_NOTE.contains("not the contents of a real copy"));
        assert!(NO_EV.contains("No expected value is available"));
        let text = tool().description.unwrap_or_default().to_string();
        for phrase in [
            "ONE simulated opening",
            "never as the contents of a copy",
            "`available: false`",
            "not an error and not zero",
            "36 packs",
            "1200 cards",
        ] {
            assert!(text.contains(phrase), "{phrase}");
        }
    }
}
