//! **God Packs**: the all-rare pack a set hides at published odds in place of an ordinary
//! booster. Wizards states *how often* one turns up and *what it is made of*; MTGJSON may
//! not model it, so for the sets in [`SPECS`] this adds it to the configuration the booster
//! pass built ([`super::boosters`]) as one more pack variant.
//!
//! Pure, like the pass it belongs to. [`apply`] is the whole interface, and four rules
//! govern it:
//!
//! * **The published odds are exact.** Every existing variant's weight is multiplied by
//!   `N - 1` and the God Pack takes their old sum, so it is exactly one pack in `N` and the
//!   others keep their proportions. It goes **last**, so no existing variant's index moves.
//! * **The cards come from the configuration's own sheets.** Which card a God Pack slot holds
//!   isn't published, so each slot draws the set's own rares and mythics of its finish and
//!   frame, weighted by the copies an *ordinary* pack of this booster is expected to hold.
//!   That keeps their relative scarcity — a collector sheet can carry a serialized headliner
//!   at a tiny weight, which an even spread would deal like any other rare.
//! * **Upstream wins.** A variant that already deals the spec's rares off all-rare sheets
//!   *is* the God Pack: it is flagged and its own odds kept, so an entry here retires itself
//!   once MTGJSON models the pack.
//! * **All or nothing.** A slot that can't be filled, or a weight that doesn't fit, adds
//!   nothing and warns. A configuration no spec names is left untouched — its seeded roll
//!   stream is a wire contract.
//!
//! The celebration card a Nauctis God Pack also holds is not a catalog card: it is neither
//! dealt nor counted.

use std::collections::{BTreeMap, HashMap};

use super::boosters::{RawBoosterConfig, RawSheet, RawVariant};
use super::model::{BoosterConfig, CardEntry, Indexes};

/// What a God Pack slot draws from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pool {
    /// Rares and mythics in their default frame.
    DefaultFrame,
    /// Rares and mythics with a Booster Fun treatment.
    BoosterFun,
    BasicLand,
}

impl Pool {
    fn admits(self, card: &CardEntry) -> bool {
        match self {
            Self::DefaultFrame => card.rarity.is_rare_or_mythic() && !card.booster_fun(),
            Self::BoosterFun => card.rarity.is_rare_or_mythic() && card.booster_fun(),
            Self::BasicLand => card.basic_land,
        }
    }
}

/// One slot of a God Pack: `count` cards off a sheet of its own.
#[derive(Debug)]
struct Slot {
    /// The derived sheet's name, which reaches the wire as every sheet's does.
    sheet: &'static str,
    count: u32,
    foil: bool,
    pool: Pool,
}

/// One booster's published God Pack.
#[derive(Debug)]
struct Spec {
    /// Lowercased set code.
    set_code: &'static str,
    /// MTGJSON's keys for the booster, matched exactly: a sample or a prerelease pack is a
    /// different product.
    codes: &'static [&'static str],
    /// One pack in this many.
    one_in: u64,
    slots: &'static [Slot],
}

impl Spec {
    /// How many rares and mythics the pack deals — what tells an upstream God Pack apart.
    fn rare_or_mythic_count(&self) -> u32 {
        self.slots
            .iter()
            .filter(|slot| slot.pool != Pool::BasicLand)
            .map(|slot| slot.count)
            .sum()
    }
}

/// Every published God Pack. Adding or changing one is a `DERIVATION_VERSION` bump
/// ([`super::ingest`]).
const SPECS: &[Spec] = &[
    // Nauctis (2027-02-05), the Booster Pack — the renamed Play Booster.
    // https://magic.wizards.com/en/news/feature/collecting-nauctis-the-sunken-realm
    Spec {
        set_code: "nau",
        codes: &["play", "default"],
        one_in: 1_000,
        slots: &[
            Slot {
                sheet: "godPackRareMythic",
                count: 10,
                foil: false,
                pool: Pool::DefaultFrame,
            },
            Slot {
                sheet: "godPackBoosterFun",
                count: 2,
                foil: false,
                pool: Pool::BoosterFun,
            },
            Slot {
                sheet: "godPackFoilBoosterFun",
                count: 2,
                foil: true,
                pool: Pool::BoosterFun,
            },
        ],
    },
    // Nauctis, the Collector Booster.
    // https://magic.wizards.com/en/news/feature/collecting-nauctis-the-sunken-realm
    Spec {
        set_code: "nau",
        codes: &["collector"],
        one_in: 300,
        slots: &[
            Slot {
                sheet: "godPackFoilLand",
                count: 1,
                foil: true,
                pool: Pool::BasicLand,
            },
            Slot {
                sheet: "godPackFoilRareMythic",
                count: 3,
                foil: true,
                pool: Pool::DefaultFrame,
            },
            Slot {
                sheet: "godPackBoosterFun",
                count: 3,
                foil: false,
                pool: Pool::BoosterFun,
            },
            Slot {
                sheet: "godPackFoilBoosterFun",
                count: 5,
                foil: true,
                pool: Pool::BoosterFun,
            },
        ],
    },
];

/// Whether `sheet` names a sheet [`apply`] derived, rather than one upstream states — what
/// lets a read say whose odds the cards inside a God Pack are drawn at.
pub(crate) fn is_derived_sheet(sheet: &str) -> bool {
    SPECS
        .iter()
        .flat_map(|spec| spec.slots)
        .any(|slot| slot.sheet == sheet)
}

/// Give `built` its published God Pack, when a spec names the booster (see the module note).
/// `source` is the upstream configuration `built` was resolved from: its sheets still name
/// cards by `uuid`, which is where their rarity and frame hang.
pub(super) fn apply(built: &mut RawBoosterConfig, source: &BoosterConfig, idx: &Indexes) {
    let Some(spec) = SPECS
        .iter()
        .find(|spec| spec.set_code == built.set_code && spec.codes.contains(&built.code.as_str()))
    else {
        return;
    };
    let own: HashMap<&str, &CardEntry> = idx
        .set(spec.set_code)
        .map(|data| data.cards.as_slice())
        .unwrap_or_default()
        .iter()
        .filter_map(|card| Some((card.uuid.as_deref()?, card)))
        .collect();

    if flag_upstream(spec, built, source, &own) {
        return;
    }
    if let Err(reason) = inject(spec, built, source, &own) {
        tracing::warn!(
            set = %built.set_code,
            booster = %built.code,
            reason,
            "mtgjson: no God Pack added to this booster"
        );
    }
}

/// Flag every variant that already is the God Pack; `true` when there is one. It deals at
/// least the spec's rares and mythics off sheets whose cards of this set are all rare or
/// mythic, a basic land aside (the pack's own land may share their sheet) — a sheet holding
/// no rare or mythic of the set says nothing either way, so it doesn't count.
fn flag_upstream(
    spec: &Spec,
    built: &mut RawBoosterConfig,
    source: &BoosterConfig,
    own: &HashMap<&str, &CardEntry>,
) -> bool {
    let all_rare = |name: &str| {
        let Some(sheet) = source.sheets.get(name) else {
            return false;
        };
        let mut known = sheet
            .cards
            .iter()
            .filter_map(|(uuid, _)| own.get(&**uuid))
            .filter(|card| !card.basic_land)
            .peekable();
        known.peek().is_some() && known.all(|card| card.rarity.is_rare_or_mythic())
    };
    let mut found = false;
    for variant in &mut built.variants {
        let dealt: u64 = variant
            .slots
            .iter()
            .filter(|(sheet, _)| all_rare(sheet))
            .map(|&(_, count)| u64::from(count))
            .sum();
        if dealt >= u64::from(spec.rare_or_mythic_count()) {
            variant.god_pack = true;
            found = true;
        }
    }
    found
}

/// Add the God Pack's sheets and its variant, or say why not and change nothing.
fn inject(
    spec: &Spec,
    built: &mut RawBoosterConfig,
    source: &BoosterConfig,
    own: &HashMap<&str, &CardEntry>,
) -> Result<(), &'static str> {
    let ordinary: u64 = built
        .variants
        .iter()
        .try_fold(0u64, |sum, variant| sum.checked_add(variant.weight))
        .ok_or("the variant weights overflow")?;
    if ordinary == 0 {
        return Err("the booster has no variant to roll");
    }
    // The new total is `ordinary × N`, and the stored column is an `i64`. Every new weight is
    // a share of it, so nothing below can overflow once it fits.
    ordinary
        .checked_mul(spec.one_in)
        .filter(|&total| i64::try_from(total).is_ok())
        .ok_or("the variant weights overflow")?;

    let mut sheets: Vec<RawSheet> = Vec::with_capacity(spec.slots.len());
    for slot in spec.slots {
        if built.sheets.iter().any(|sheet| sheet.name == slot.sheet) {
            return Err("upstream already has a sheet of that name");
        }
        sheets.push(derive_sheet(slot, built, source, own, ordinary)?);
    }

    for variant in &mut built.variants {
        variant.weight *= spec.one_in - 1;
    }
    let mut slots: Vec<(String, u32)> = spec
        .slots
        .iter()
        .map(|slot| (slot.sheet.to_string(), slot.count))
        .collect();
    slots.sort();
    built.variants.push(RawVariant {
        weight: ordinary,
        slots,
        god_pack: true,
    });
    built.sheets.extend(sheets);
    built.sheets.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(())
}

/// The weight the likeliest card of a derived sheet takes; every other one scales to it. Far
/// inside a `u32`, and large enough that a card a million times scarcer keeps three digits.
const TOP_WEIGHT: f64 = 1_000_000_000.0;

/// One slot's sheet: the set's own cards the slot admits, weighted by the copies an ordinary
/// pack is expected to hold of each **in the slot's finish**.
///
/// A `fixed` source sheet is skipped (its weights aren't odds). A card with no Scryfall id
/// drops out while its weight stays in `total_weight`, as on any other sheet, and only the
/// cards that remain count towards filling the slot.
fn derive_sheet(
    slot: &Slot,
    built: &RawBoosterConfig,
    source: &BoosterConfig,
    own: &HashMap<&str, &CardEntry>,
    ordinary: u64,
) -> Result<RawSheet, &'static str> {
    // Keyed by Scryfall id (or, lacking one, by uuid), so two uuids of one printing — a
    // double-faced card's faces — are one card, and the order is the same every time.
    let mut copies: BTreeMap<Result<&str, &str>, f64> = BTreeMap::new();
    for variant in &built.variants {
        let chance = variant.weight as f64 / ordinary as f64;
        for (name, count) in &variant.slots {
            let Some(sheet) = source
                .sheets
                .get(name)
                .filter(|sheet| !sheet.fixed && sheet.foil == slot.foil)
            else {
                continue;
            };
            let total = sheet
                .total_weight
                .unwrap_or_else(|| sheet.cards.iter().map(|&(_, w)| u64::from(w)).sum());
            for (uuid, weight) in &sheet.cards {
                let Some(card) = own.get(&**uuid).filter(|card| slot.pool.admits(card)) else {
                    continue;
                };
                if *weight == 0 || *count == 0 {
                    continue;
                }
                let key = card.identifiers.scryfall_id.as_deref().ok_or(&**uuid);
                // A weighted card means a positive total, so this is always finite.
                *copies.entry(key).or_default() +=
                    chance * f64::from(*count) * f64::from(*weight) / total as f64;
            }
        }
    }

    let most = copies.values().copied().fold(0.0, f64::max);
    let mut total_weight = 0u64;
    let mut cards: Vec<(String, u32)> = Vec::with_capacity(copies.len());
    for (key, expected) in copies {
        let weight = (expected / most * TOP_WEIGHT).round().max(1.0) as u32;
        total_weight += u64::from(weight);
        if let Ok(scryfall) = key {
            cards.push((scryfall.to_string(), weight));
        }
    }
    if cards.len() < slot.count as usize {
        return Err("the booster's own sheets hold too few cards for a slot");
    }
    Ok(RawSheet {
        name: slot.sheet.to_string(),
        foil: slot.foil,
        balance_colors: false,
        allow_duplicates: false,
        fixed: false,
        total_weight,
        cards,
    })
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use serde_json::{Value, json};

    use super::*;
    use crate::mtgjson::boosters::configs_from;
    use crate::mtgjson::model::AllPrintings;

    /// One card row. Its Scryfall id is its uuid with an `sf-` prefix.
    fn card(uuid: &str, rarity: &str, booster_fun: bool, basic: bool) -> Value {
        json!({
            "uuid": uuid,
            "setCode": "NAU",
            "identifiers": { "scryfallId": format!("sf-{uuid}") },
            "rarity": rarity,
            "borderColor": if booster_fun { "borderless" } else { "black" },
            "supertypes": if basic { json!(["Basic"]) } else { json!([]) },
        })
    }

    /// Twelve default-frame rares and a mythic, six Booster Fun rares and a serialized-style
    /// headliner, a common, an uncommon with a treatment, a basic and a nonbasic land.
    fn cards() -> Vec<Value> {
        let mut cards: Vec<Value> = (1..=12)
            .map(|n| card(&format!("r{n:02}"), "rare", false, false))
            .collect();
        cards.extend((1..=6).map(|n| card(&format!("bf{n}"), "rare", true, false)));
        cards.push(card("m1", "mythic", false, false));
        cards.push(card("headliner", "mythic", true, false));
        cards.push(card("c1", "common", false, false));
        cards.push(card("u1", "uncommon", true, false));
        cards.push(card("island", "common", false, true));
        cards.push(card("dual", "common", false, false));
        cards
    }

    /// `uuid -> weight` for the given names, plus every default-frame rare at `rare` and every
    /// Booster Fun one at `fun` (0 = left out).
    fn sheet(foil: bool, rare: u32, fun: u32, others: &[(&str, u32)]) -> Value {
        let mut cards = serde_json::Map::new();
        for n in 1..=12 {
            if rare > 0 {
                cards.insert(format!("r{n:02}"), json!(rare));
            }
        }
        for n in 1..=6 {
            if fun > 0 {
                cards.insert(format!("bf{n}"), json!(fun));
            }
        }
        for (uuid, weight) in others {
            cards.insert((*uuid).to_string(), json!(weight));
        }
        json!({ "foil": foil, "cards": cards })
    }

    /// An ordinary booster able to fill either spec's slots.
    fn booster() -> Value {
        json!({
            "name": "Booster Pack",
            "boosters": [
                { "contents": { "common": 7, "rareMythic": 1, "foil": 1 }, "weight": 3 },
                { "contents": { "common": 6, "rareMythic": 1, "foil": 1, "fun": 1 },
                  "weight": 1 }
            ],
            "sheets": {
                "common": sheet(false, 0, 0, &[("c1", 1), ("u1", 1), ("dual", 1)]),
                "rareMythic": sheet(false, 2, 0, &[("m1", 1)]),
                "foil": sheet(true, 10, 5, &[("m1", 5), ("headliner", 1), ("c1", 500),
                                             ("island", 50), ("dual", 50)]),
                "fun": sheet(false, 0, 1_000, &[("headliner", 1), ("u1", 4_000)])
            }
        })
    }

    fn build(set: &str, code: &str, booster: Value) -> RawBoosterConfig {
        build_with(set, code, booster, cards())
    }

    fn build_with(set: &str, code: &str, booster: Value, cards: Vec<Value>) -> RawBoosterConfig {
        let document = json!({ "data": { set: { "cards": cards, "booster": { code: booster } } } });
        let all: AllPrintings = serde_json::from_value(document).expect("fixture parses");
        let idx = Indexes::build(&all);
        let referenced = HashSet::from([(set.to_lowercase(), code.to_string())]);
        configs_from(&all, &idx, &referenced)
            .pop()
            .expect("the configuration")
    }

    fn derived<'a>(config: &'a RawBoosterConfig, name: &str) -> &'a RawSheet {
        config
            .sheets
            .iter()
            .find(|sheet| sheet.name == name)
            .expect("the derived sheet")
    }

    fn ids(sheet: &RawSheet) -> Vec<&str> {
        sheet.cards.iter().map(|(id, _)| id.as_str()).collect()
    }

    fn weight(sheet: &RawSheet, id: &str) -> u32 {
        sheet
            .cards
            .iter()
            .find(|(card, _)| card == id)
            .expect("the card is on the sheet")
            .1
    }

    /// The pre-God-Pack shape: what the same booster builds to in a set no spec names.
    fn untouched(code: &str, booster: Value) -> RawBoosterConfig {
        RawBoosterConfig {
            set_code: "nau".to_string(),
            ..build("XXX", code, booster)
        }
    }

    #[test]
    fn specs_are_sound() {
        let mut seen = HashSet::new();
        for spec in SPECS {
            assert!(spec.one_in > 1);
            assert_eq!(spec.set_code, spec.set_code.to_lowercase());
            for code in spec.codes {
                assert!(seen.insert((spec.set_code, code)), "one spec per booster");
            }
            let names: HashSet<&str> = spec.slots.iter().map(|slot| slot.sheet).collect();
            assert_eq!(names.len(), spec.slots.len(), "one sheet per slot");
            assert!(spec.slots.iter().all(|slot| slot.count > 0));
        }
        assert_eq!(SPECS[0].rare_or_mythic_count(), 14);
        assert_eq!(SPECS[1].rare_or_mythic_count(), 11);
        assert!(is_derived_sheet("godPackFoilLand"));
        assert!(!is_derived_sheet("rareMythic"));
    }

    /// The published odds come out exactly, the ordinary variants keep their order and their
    /// proportions, and the God Pack is the last one.
    #[test]
    fn the_god_pack_is_exactly_one_pack_in_n() {
        for (code, one_in) in [("play", 1_000), ("default", 1_000), ("collector", 300)] {
            let config = build("NAU", code, booster());
            let weights: Vec<u64> = config.variants.iter().map(|v| v.weight).collect();
            assert_eq!(weights, vec![3 * (one_in - 1), one_in - 1, 4], "{code}");
            assert_eq!(weights.iter().sum::<u64>(), 4 * one_in, "{code}");
            let flags: Vec<bool> = config.variants.iter().map(|v| v.god_pack).collect();
            assert_eq!(flags, vec![false, false, true], "{code}");
        }
    }

    #[test]
    fn a_booster_pack_slot_holds_its_own_finish_and_frame() {
        let config = build("NAU", "play", booster());
        assert_eq!(
            config.variants[2].slots,
            vec![
                ("godPackBoosterFun".to_string(), 2),
                ("godPackFoilBoosterFun".to_string(), 2),
                ("godPackRareMythic".to_string(), 10),
            ]
        );
        let default_frame = derived(&config, "godPackRareMythic");
        assert!(!default_frame.foil);
        assert_eq!(default_frame.cards.len(), 13, "twelve rares and a mythic");
        assert!(ids(default_frame).contains(&"sf-m1"));
        assert!(!ids(default_frame).iter().any(|id| id.contains("bf")));

        let fun = ["sf-bf1", "sf-bf2", "sf-bf3", "sf-bf4", "sf-bf5", "sf-bf6"];
        for (name, foil) in [
            ("godPackBoosterFun", false),
            ("godPackFoilBoosterFun", true),
        ] {
            let sheet = derived(&config, name);
            assert_eq!(sheet.foil, foil);
            assert_eq!(
                ids(sheet),
                [fun.as_slice(), &["sf-headliner"]].concat(),
                "no uncommon, whatever its treatment"
            );
            assert!(!sheet.allow_duplicates && !sheet.balance_colors && !sheet.fixed);
            let stored: u64 = sheet.cards.iter().map(|&(_, w)| u64::from(w)).sum();
            assert_eq!(sheet.total_weight, stored);
        }
        let names: Vec<&str> = config.sheets.iter().map(|s| s.name.as_str()).collect();
        assert!(names.is_sorted(), "{names:?}");
    }

    #[test]
    fn a_collector_pack_adds_a_foil_basic_land() {
        let config = build("NAU", "collector", booster());
        assert_eq!(
            config.variants[2].slots,
            vec![
                ("godPackBoosterFun".to_string(), 3),
                ("godPackFoilBoosterFun".to_string(), 5),
                ("godPackFoilLand".to_string(), 1),
                ("godPackFoilRareMythic".to_string(), 3),
            ]
        );
        let land = derived(&config, "godPackFoilLand");
        assert!(land.foil);
        assert_eq!(ids(land), vec!["sf-island"], "a nonbasic is not one");
        let default_frame = derived(&config, "godPackFoilRareMythic");
        assert!(default_frame.foil);
        assert_eq!(default_frame.cards.len(), 13, "twelve rares and a mythic");
        assert!(!ids(default_frame).iter().any(|id| id.contains("bf")));
        for (name, foil) in [
            ("godPackBoosterFun", false),
            ("godPackFoilBoosterFun", true),
        ] {
            let sheet = derived(&config, name);
            assert_eq!(sheet.foil, foil, "{name}");
            assert_eq!(
                ids(sheet),
                [
                    "sf-bf1",
                    "sf-bf2",
                    "sf-bf3",
                    "sf-bf4",
                    "sf-bf5",
                    "sf-bf6",
                    "sf-headliner"
                ],
                "{name}"
            );
        }
    }

    /// Relative scarcity carries over from the ordinary sheets: a mythic stays half as likely
    /// as a rare, and a headliner printed at a sliver of a rare's weight keeps that sliver.
    #[test]
    fn a_card_keeps_its_relative_scarcity() {
        let config = build("NAU", "play", booster());
        let default_frame = derived(&config, "godPackRareMythic");
        assert_eq!(weight(default_frame, "sf-r01"), 1_000_000_000);
        assert_eq!(weight(default_frame, "sf-m1"), 500_000_000);
        let fun = derived(&config, "godPackBoosterFun");
        assert_eq!(weight(fun, "sf-bf1"), 1_000_000_000);
        assert_eq!(weight(fun, "sf-headliner"), 1_000_000);
    }

    /// A card on several sheets weighs what an ordinary pack is expected to hold of it over
    /// all of them: each sheet's share, by how often and how many times it is drawn.
    #[test]
    fn weights_add_up_over_variants_and_sheets() {
        let mut upstream = booster();
        // `wild` is drawn twice, in one pack of four: 0.25 x 2 x 1/4 = 1/8 of an `r01`, on top
        // of the 1 x 2/25 its own rare slot gives every rare.
        upstream["sheets"]["wild"] = json!({ "totalWeight": 4, "cards": { "r01": 1, "c1": 3 } });
        upstream["boosters"][1]["contents"]["wild"] = json!(2);
        let config = build("NAU", "play", upstream);
        let sheet = derived(&config, "godPackRareMythic");
        assert_eq!(weight(sheet, "sf-r01"), 1_000_000_000);
        let expected = (2.0_f64 / 25.0) / (2.0 / 25.0 + 0.125) * 1e9;
        assert_eq!(weight(sheet, "sf-r02"), expected.round() as u32);
    }

    /// A fixed sheet's weights aren't odds, and another set's card is not this set's rare.
    #[test]
    fn fixed_sheets_and_other_sets_are_not_sources() {
        let mut upstream = booster();
        upstream["sheets"]["fixed"] = json!({ "fixed": true, "cards": { "extra": 1 } });
        upstream["sheets"]["guest"] = json!({ "cards": { "foreign": 1 } });
        upstream["boosters"][0]["contents"]["fixed"] = json!(1);
        upstream["boosters"][0]["contents"]["guest"] = json!(1);
        let mut own = cards();
        own.push(card("extra", "rare", false, false));
        let document = json!({ "data": {
            "NAU": { "cards": own, "booster": { "play": upstream } },
            "SPG": { "cards": [card("foreign", "mythic", false, false)] }
        } });
        let all: AllPrintings = serde_json::from_value(document).expect("fixture parses");
        let idx = Indexes::build(&all);
        let referenced = HashSet::from([("nau".to_string(), "play".to_string())]);
        let config = configs_from(&all, &idx, &referenced).pop().expect("built");
        let sheet = derived(&config, "godPackRareMythic");
        assert_eq!(sheet.cards.len(), 13);
        assert!(!ids(sheet).contains(&"sf-extra"));
        assert!(!ids(sheet).contains(&"sf-foreign"));
    }

    /// A card with no Scryfall id can't be dealt, but its weight stays in the total.
    #[test]
    fn an_unresolved_card_keeps_its_weight_in_the_total() {
        let mut own = cards();
        own[0]["identifiers"] = json!({});
        let config = build_with("NAU", "play", booster(), own);
        let sheet = derived(&config, "godPackRareMythic");
        assert_eq!(sheet.cards.len(), 12);
        let stored: u64 = sheet.cards.iter().map(|&(_, w)| u64::from(w)).sum();
        assert_eq!(sheet.total_weight - stored, 1_000_000_000);
    }

    /// Only the named set and the named boosters: anything else builds as it always did.
    #[test]
    fn other_sets_and_sample_boosters_are_untouched() {
        let other = build("XXX", "play", booster());
        assert_eq!(other.variants.len(), 2);
        assert_eq!(other.variants[0].weight, 3);
        assert!(other.variants.iter().all(|v| !v.god_pack));
        assert_eq!(other.sheets.len(), 4);
        for code in ["collector-sample", "prerelease", "draft"] {
            assert_eq!(build("NAU", code, booster()), untouched(code, booster()));
        }
    }

    /// Once upstream models the pack itself, its variant is flagged and its odds stand.
    #[test]
    fn an_upstream_god_pack_is_flagged_and_not_duplicated() {
        let mut upstream = booster();
        upstream["sheets"]["jackpot"] = sheet(false, 1, 1, &[("m1", 1)]);
        upstream["boosters"]
            .as_array_mut()
            .expect("variants")
            .insert(1, json!({ "contents": { "jackpot": 14 }, "weight": 2 }));
        let config = build("NAU", "play", upstream.clone());
        let flags: Vec<(u64, bool)> = config
            .variants
            .iter()
            .map(|v| (v.weight, v.god_pack))
            .collect();
        assert_eq!(flags, vec![(3, false), (2, true), (1, false)]);
        assert_eq!(config.sheets.len(), 5, "no sheet was derived");

        // The pack's basic land on the same sheet doesn't hide it.
        let mut with_land = upstream.clone();
        with_land["sheets"]["jackpot"]["cards"]["island"] = json!(1);
        let with_land = build("NAU", "play", with_land);
        assert!(with_land.variants.len() == 3 && with_land.variants[1].god_pack);

        // One rare short of the published pack, or a single common on the sheet, and it is an
        // ordinary variant like the rest.
        upstream["boosters"][1]["contents"]["jackpot"] = json!(13);
        let short = build("NAU", "play", upstream.clone());
        assert_eq!(short.variants.len(), 4);
        assert!(!short.variants[1].god_pack && short.variants[3].god_pack);
        upstream["boosters"][1]["contents"]["jackpot"] = json!(14);
        upstream["sheets"]["jackpot"]["cards"]["c1"] = json!(1);
        assert!(!build("NAU", "play", upstream).variants[1].god_pack);
    }

    /// Upstream would split the pack across its sheets, so the rares are counted over all of
    /// them — and a collector pack's own land sheet doesn't count towards them.
    #[test]
    fn an_upstream_god_pack_split_across_sheets_is_flagged() {
        let collector = |fun: u32| {
            let mut upstream = booster();
            upstream["sheets"]["jackpotRare"] = sheet(true, 1, 0, &[("m1", 1)]);
            upstream["sheets"]["jackpotFun"] = sheet(false, 0, 1, &[]);
            upstream["sheets"]["jackpotFoilFun"] = sheet(true, 0, 1, &[]);
            upstream["sheets"]["jackpotLand"] = sheet(true, 0, 0, &[("island", 1)]);
            upstream["boosters"]
                .as_array_mut()
                .expect("variants")
                .push(json!({
                    "contents": {
                        "jackpotRare": 3, "jackpotFun": 3, "jackpotFoilFun": fun, "jackpotLand": 1
                    },
                    "weight": 1
                }));
            build("NAU", "collector", upstream)
        };
        let whole = collector(5);
        assert_eq!(whole.variants.len(), 3);
        assert!(whole.variants[2].god_pack);
        // Ten rares and the land are eleven cards, but not eleven rares.
        let short = collector(4);
        assert_eq!(short.variants.len(), 4);
        assert!(!short.variants[2].god_pack && short.variants[3].god_pack);
    }

    /// Nothing half-done: a slot its sheets can't fill, an overflowing total, an empty
    /// booster or a clashing sheet name leaves the configuration exactly as it was built.
    #[test]
    fn a_god_pack_that_cannot_be_built_changes_nothing() {
        let mut too_few = booster();
        too_few["sheets"]["rareMythic"] = json!({ "cards": {
            "r01": 1, "r02": 1, "r03": 1, "r04": 1, "r05": 1, "r06": 1, "r07": 1, "r08": 1,
            "r09": 1
        } });
        let mut no_fun = booster();
        no_fun["sheets"]["fun"] = json!({ "cards": {} });
        let mut huge = booster();
        huge["boosters"][0]["weight"] = json!(i64::MAX / 1_000 + 1);
        let mut empty = booster();
        empty["boosters"] = json!([]);
        let mut clash = booster();
        clash["sheets"]["godPackBoosterFun"] = json!({ "cards": { "c1": 1 } });
        for upstream in [too_few, no_fun, huge, empty, clash] {
            assert_eq!(
                build("NAU", "play", upstream.clone()),
                untouched("play", upstream)
            );
        }
    }
}
