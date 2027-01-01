//! Trimmed serde shapes for MTGJSON's `AllPrintings.json`, plus the **pure** resolution
//! of a sealed product's contents into per-card membership rows.
//!
//! Only the handful of fields the sealed-contents feature needs are deserialized (serde
//! ignores the rest), so parsing the ~600 MB document retains on the order of 100 MB of
//! structs rather than the whole tree. The shapes were verified against a live
//! `AllPrintings.json` build; see [`super`] for the field-by-field mapping notes.
//!
//! [`build_memberships`] is the testable heart of the ingest: given a parsed
//! `AllPrintings`, it walks every set's `sealedProduct[]` and resolves each product's
//! `contents` down to individual cards, tagged with the membership bucket
//! (`contains` / `booster` / `variable`). It is a pure function — no DB, no network — so
//! the mapping is unit-tested against a synthetic fixture.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};

use serde::Deserialize;

use crate::entities::sealed_component::ComponentKind;
use crate::entities::sealed_content::Membership;

use super::sld;

// ---------- Serde shapes (trimmed to what we consume) ----------

/// The top-level `AllPrintings.json`: `{ "meta": …, "data": { "<SET>": {…} } }`. Set
/// codes are keyed **uppercase** here; content references use lowercase, so all
/// resolution lowercases before matching.
#[derive(Debug, Deserialize)]
pub struct AllPrintings {
    #[serde(default)]
    pub data: HashMap<String, SetData>,
}

/// One set's data. We keep its cards (for the `uuid`/`(set,number)` -> Scryfall bridge),
/// its tokens (the Secret Lair token bridge — see [`Indexes`]), its sealed products,
/// booster configs, and precon decks.
#[derive(Debug, Default, Deserialize)]
pub struct SetData {
    #[serde(default)]
    pub cards: Vec<CardEntry>,
    /// The set's token printings (`data.<SET>.tokens[]`, the same row shape as `cards`). Read
    /// only to build the Secret Lair token bridge (see [`Indexes`]); tolerant of a stated
    /// `null`, since one null here would otherwise fail the whole document.
    #[serde(default, deserialize_with = "null_as_empty")]
    pub tokens: Vec<CardEntry>,
    #[serde(default, rename = "sealedProduct")]
    pub sealed_product: Vec<SealedProduct>,
    #[serde(default)]
    pub booster: HashMap<String, BoosterConfig>,
    #[serde(default)]
    pub decks: Vec<Deck>,
}

/// A card row — its MTGJSON `uuid` plus the Scryfall id and `(setCode, number)` used to
/// resolve booster-sheet / deck references (which reference cards by `uuid` only) onto
/// our catalog.
#[derive(Debug, Deserialize)]
pub struct CardEntry {
    #[serde(default)]
    pub uuid: Option<String>,
    #[serde(default)]
    pub identifiers: CardIdentifiers,
    #[serde(default, rename = "setCode")]
    pub set_code: Option<String>,
    #[serde(default)]
    pub number: Option<String>,
    /// What a derived God Pack sheet selects on ([`super::god_packs`]), with the four flags
    /// below. All are read through [`Strings`], so a shape upstream never promised costs the
    /// card the trait, never the document; and they are compact values rather than the
    /// strings themselves, because there is one of these per card in `AllPrintings`.
    #[serde(default, deserialize_with = "card_rarity")]
    pub rarity: CardRarity,
    /// One of the three traits [`Self::booster_fun`] reads, here from `promoTypes`.
    #[serde(
        default,
        rename = "promoTypes",
        deserialize_with = "names_booster_fun_promo"
    )]
    pub booster_fun_promo: bool,
    /// A showcase or extended-art frame (`frameEffects`).
    #[serde(
        default,
        rename = "frameEffects",
        deserialize_with = "names_booster_fun_frame"
    )]
    pub booster_fun_frame: bool,
    #[serde(default, rename = "borderColor", deserialize_with = "names_borderless")]
    pub borderless: bool,
    /// A basic land: `supertypes` names `Basic`, which only lands carry.
    #[serde(default, rename = "supertypes", deserialize_with = "names_basic")]
    pub basic_land: bool,
}

impl CardEntry {
    /// A **Booster Fun** printing, as opposed to the card's default frame: borderless,
    /// showcase or extended art, or a headliner. Read off the treatment itself because the
    /// `boosterfun` promo type can't be relied on — MTGJSON names it on no more than a stray
    /// card of any set since Lorwyn Eclipsed (2026-01). Where it does, the two agree.
    pub fn booster_fun(&self) -> bool {
        self.booster_fun_promo || self.booster_fun_frame || self.borderless
    }
}

/// A card's rarity, as far as anything here tells them apart. Everything that isn't a rare
/// or a mythic — including a value we don't know — is [`Self::Other`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CardRarity {
    Mythic,
    Rare,
    #[default]
    Other,
}

impl CardRarity {
    pub fn is_rare_or_mythic(self) -> bool {
        matches!(self, Self::Rare | Self::Mythic)
    }
}

fn card_rarity<'de, D>(de: D) -> Result<CardRarity, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let mut rarity = CardRarity::Other;
    de.deserialize_any(Strings(&mut |value| {
        rarity = match value {
            "mythic" => CardRarity::Mythic,
            "rare" => CardRarity::Rare,
            _ => CardRarity::Other,
        }
    }))?;
    Ok(rarity)
}

fn names_booster_fun_promo<'de, D>(de: D) -> Result<bool, D::Error>
where
    D: serde::Deserializer<'de>,
{
    names_any(de, &["boosterfun", "headliner"])
}

fn names_booster_fun_frame<'de, D>(de: D) -> Result<bool, D::Error>
where
    D: serde::Deserializer<'de>,
{
    names_any(de, &["showcase", "extendedart"])
}

fn names_borderless<'de, D>(de: D) -> Result<bool, D::Error>
where
    D: serde::Deserializer<'de>,
{
    names_any(de, &["borderless"])
}

fn names_basic<'de, D>(de: D) -> Result<bool, D::Error>
where
    D: serde::Deserializer<'de>,
{
    names_any(de, &["Basic"])
}

/// Whether the value names any of `wanted`, as itself or as an array element.
fn names_any<'de, D>(de: D, wanted: &[&str]) -> Result<bool, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let mut found = false;
    de.deserialize_any(Strings(&mut |value| found |= wanted.contains(&value)))?;
    Ok(found)
}

/// Hands every string in a value — the string itself, or each one in an array — to the
/// callback without keeping any, and reads past everything else (`null`, a number, an
/// object). Any well-formed JSON is accepted: see [`Weight`] for why.
struct Strings<'f>(&'f mut dyn FnMut(&str));

impl<'de> serde::de::Visitor<'de> for Strings<'_> {
    type Value = ();
    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("any value")
    }
    fn visit_str<E>(self, value: &str) -> Result<(), E> {
        (self.0)(value);
        Ok(())
    }
    fn visit_bool<E>(self, _: bool) -> Result<(), E> {
        Ok(())
    }
    fn visit_u64<E>(self, _: u64) -> Result<(), E> {
        Ok(())
    }
    fn visit_i64<E>(self, _: i64) -> Result<(), E> {
        Ok(())
    }
    fn visit_f64<E>(self, _: f64) -> Result<(), E> {
        Ok(())
    }
    fn visit_unit<E>(self) -> Result<(), E> {
        Ok(())
    }
    fn visit_none<E>(self) -> Result<(), E> {
        Ok(())
    }
    fn visit_some<D>(self, de: D) -> Result<(), D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        de.deserialize_any(self)
    }
    fn visit_seq<A>(self, mut seq: A) -> Result<(), A::Error>
    where
        A: serde::de::SeqAccess<'de>,
    {
        while seq.next_element_seed(Strings(&mut *self.0))?.is_some() {}
        Ok(())
    }
    fn visit_map<A>(self, mut map: A) -> Result<(), A::Error>
    where
        A: serde::de::MapAccess<'de>,
    {
        while map
            .next_entry::<serde::de::IgnoredAny, serde::de::IgnoredAny>()?
            .is_some()
        {}
        Ok(())
    }
}

impl<'de> serde::de::DeserializeSeed<'de> for Strings<'_> {
    type Value = ();
    fn deserialize<D>(self, de: D) -> Result<(), D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        de.deserialize_any(self)
    }
}

#[derive(Debug, Default, Deserialize)]
pub struct CardIdentifiers {
    #[serde(default, rename = "scryfallId")]
    pub scryfall_id: Option<String>,
}

/// A sealed product with its TCGplayer id (the join onto our `products` table) and its
/// `contents` breakdown. `uuid` lets a parent product's `sealed` reference find it.
#[derive(Debug, Deserialize)]
pub struct SealedProduct {
    #[serde(default)]
    pub uuid: Option<String>,
    #[serde(default)]
    pub identifiers: SealedIdentifiers,
    #[serde(default)]
    pub contents: Option<Contents>,
}

#[derive(Debug, Default, Deserialize)]
pub struct SealedIdentifiers {
    #[serde(default, rename = "tcgplayerProductId")]
    pub tcgplayer_product_id: Option<String>,
}

/// The six content categories. Card resolution ([`build_memberships`]) consumes five and
/// ignores `other` (non-card); the composition builder ([`build_compositions`]) consumes
/// `sealed` / `deck` / `card` / `other` (the physical "what's in the box" line items).
#[derive(Debug, Default, Deserialize)]
pub struct Contents {
    #[serde(default)]
    pub card: Vec<ContentCard>,
    #[serde(default)]
    pub deck: Vec<ContentDeck>,
    #[serde(default)]
    pub pack: Vec<ContentPack>,
    #[serde(default)]
    pub sealed: Vec<ContentSealed>,
    #[serde(default)]
    pub variable: Vec<ContentVariable>,
    /// Non-card physical extras — a spindown die, a storage box, a basic-land pack, …
    /// (`{ "name": … }`). Ignored by card resolution; surfaced by the composition builder.
    #[serde(default)]
    pub other: Vec<ContentOther>,
}

/// A directly-named card (usually a fixed promo): resolvable by `uuid` or `(set, number)`.
#[derive(Debug, Deserialize)]
pub struct ContentCard {
    #[serde(default)]
    pub uuid: Option<String>,
    #[serde(default)]
    pub set: Option<String>,
    #[serde(default)]
    pub number: Option<String>,
    #[serde(default)]
    pub foil: bool,
    /// Display name (composition line item); resolution ignores it.
    #[serde(default)]
    pub name: Option<String>,
}

/// A precon-deck reference, resolved against the set's `decks[]` by `name`.
#[derive(Debug, Deserialize)]
pub struct ContentDeck {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub set: Option<String>,
}

/// A booster-pack reference, resolved against `set.booster[code].sheets`.
#[derive(Debug, Deserialize)]
pub struct ContentPack {
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub set: Option<String>,
}

/// A nested sealed product (e.g. a box of packs), resolved by `uuid` and recursed into.
/// `count` + `name` drive the composition line item ("9× Play Booster Pack"); `uuid` is
/// both the recursion key (card resolution) and the child-product link (composition).
#[derive(Debug, Deserialize)]
pub struct ContentSealed {
    #[serde(default)]
    pub uuid: Option<String>,
    /// How many of the sub-product the parent bundles (composition quantity). Absent = 1.
    #[serde(default)]
    pub count: Option<i32>,
    /// Display name of the sub-product (composition fallback when the link doesn't resolve).
    #[serde(default)]
    pub name: Option<String>,
}

/// A non-card physical extra (`{ "name": "…Spindown" }`). Surfaced verbatim as a
/// composition line item — never resolved to a card or product.
#[derive(Debug, Deserialize)]
pub struct ContentOther {
    #[serde(default)]
    pub name: Option<String>,
}

/// A randomized ("one of these") configuration; every option is surfaced as `may be in`.
#[derive(Debug, Deserialize)]
pub struct ContentVariable {
    #[serde(default)]
    pub configs: Vec<VariableConfig>,
}

#[derive(Debug, Default, Deserialize)]
pub struct VariableConfig {
    #[serde(default)]
    pub card: Vec<ContentCard>,
    #[serde(default)]
    pub deck: Vec<ContentDeck>,
    #[serde(default)]
    pub pack: Vec<ContentPack>,
}

/// A booster configuration: the pack **variants** a booster rolls (`boosters`) and the
/// weighted print **sheets** those variants draw from. Keyed in `set.booster` by its code
/// (`play`, `collector`, `draft`, …), which is what a `contents.pack` reference names.
///
/// A pack picks one variant with probability `weight / Σ weights`, then draws each of
/// that variant's `(sheet, count)` slots from the named sheet. Upstream also states that
/// sum as `boostersTotalWeight`; it is deliberately **not** read — the stored total is
/// recomputed from the variants we keep, so the shares sum to one over what we hold, and
/// a stated total that disagreed with its own list could never skew a roll. Membership
/// resolution only needs the sheets' cards (every card a pack *can* yield); the odds are
/// [`super::boosters`]'s, which turns this into the stored booster tables.
#[derive(Debug, Deserialize)]
pub struct BoosterConfig {
    /// Upstream's display name (`Play Booster`), when it states one.
    #[serde(default)]
    pub name: Option<String>,
    /// The pack variants ("configurations" upstream). Absent on a config that states only
    /// sheets, and tolerated as an explicit `null` like every other list here.
    #[serde(default, deserialize_with = "null_as_empty")]
    pub boosters: Vec<BoosterVariant>,
    #[serde(default)]
    pub sheets: HashMap<String, Sheet>,
}

/// One pack variant: `contents` is `sheet name -> how many cards that slot draws`, and
/// `weight` is this variant's share of the configuration's total.
#[derive(Debug, Deserialize)]
pub struct BoosterVariant {
    /// `sheet -> count`, read as an ordered entry list (upstream states a JSON object, so
    /// there is no order to honour — [`super::boosters`] sorts it by sheet name).
    #[serde(default, deserialize_with = "map_entries")]
    pub contents: Vec<(Box<str>, u32)>,
    /// This variant's share of the configuration's total. Read through the same tolerance
    /// as a card's weight ([`tolerant_total`]): a `null`, float or negative costs this
    /// variant its weight (a weight-0 variant is dropped downstream), never the document.
    #[serde(default, deserialize_with = "tolerant_weight")]
    pub weight: u64,
}

/// One print sheet: the weighted card pool a slot draws from, plus the flags that say how.
#[derive(Debug, Deserialize)]
pub struct Sheet {
    /// Every card on the sheet is foil (so the slot prices at the foil price).
    #[serde(default)]
    pub foil: bool,
    /// Upstream balances colours across this sheet's picks. Recorded, never simulated.
    #[serde(default, rename = "balanceColors")]
    pub balance_colors: bool,
    /// Draws from the sheet may repeat a card. Without it, a pack's picks from one sheet
    /// are without replacement.
    #[serde(default, rename = "allowDuplicates")]
    pub allow_duplicates: bool,
    /// The sheet is a fixed list — a slot takes its cards **in order**, not at random.
    #[serde(default)]
    pub fixed: bool,
    /// The denominator a card's weight is a share of. Absent on some configurations — and
    /// read as absent when stated as `null`, zero, negative or non-finite
    /// ([`tolerant_total`]) — in which case the parsed weights are summed instead.
    #[serde(default, rename = "totalWeight", deserialize_with = "tolerant_total")]
    pub total_weight: Option<u64>,
    /// `uuid -> weight`, read as an ordered entry list rather than a map: document-wide the
    /// sheets hold on the order of a million entries, and a `HashMap` was pure table
    /// overhead on a sync path that has to fit a 1 GB instance. Fixed sheets are taken in
    /// this order, so upstream's order is preserved rather than sorted.
    #[serde(default, deserialize_with = "map_entries")]
    pub cards: Vec<(Box<str>, u32)>,
}

/// Deserialize a JSON map of `key -> weight` into an ordered `(key, weight)` list — no
/// `HashMap` built at all (see [`Sheet::cards`] for why).
fn map_entries<'de, D>(de: D) -> Result<Vec<(Box<str>, u32)>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    struct EntriesVisitor;
    impl<'de> serde::de::Visitor<'de> for EntriesVisitor {
        type Value = Vec<(Box<str>, u32)>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("a map of weights")
        }
        fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
        where
            A: serde::de::MapAccess<'de>,
        {
            // Capped pre-allocation: the size hint is attacker-controlled input on some
            // deserializers (serde_json's reader gives none), so never trust it whole.
            let mut entries = Vec::with_capacity(map.size_hint().unwrap_or(0).min(4096));
            while let Some((key, Weight(weight))) = map.next_entry::<Box<str>, Weight>()? {
                entries.push((key, weight));
            }
            Ok(entries)
        }
    }
    de.deserialize_map(EntriesVisitor)
}

/// One sheet-card / slot weight, clamped into a `u32`.
///
/// Upstream states a small positive integer, but this is a ~600 MB third-party document
/// parsed all-or-nothing: one weight arriving as `null`, a float, or a negative must cost
/// that entry its weight, not cost the whole catalog its sync (the same lesson
/// [`null_as_empty`] records). Values above `u32::MAX` saturate — a weight that large is
/// upstream nonsense, and the stored column is a `u32` share of a `u64` total.
struct Weight(u32);

impl<'de> Deserialize<'de> for Weight {
    fn deserialize<D>(de: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct WeightVisitor;
        impl<'de> serde::de::Visitor<'de> for WeightVisitor {
            type Value = Weight;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a weight")
            }
            fn visit_u64<E>(self, value: u64) -> Result<Weight, E> {
                Ok(Weight(u32::try_from(value).unwrap_or(u32::MAX)))
            }
            fn visit_i64<E>(self, value: i64) -> Result<Weight, E> {
                Ok(Weight(u32::try_from(value).unwrap_or(0)))
            }
            fn visit_f64<E>(self, value: f64) -> Result<Weight, E> {
                Ok(Weight(if value.is_finite() && value > 0.0 {
                    value.min(f64::from(u32::MAX)) as u32
                } else {
                    0
                }))
            }
            fn visit_unit<E>(self) -> Result<Weight, E> {
                Ok(Weight(0))
            }
            fn visit_none<E>(self) -> Result<Weight, E> {
                Ok(Weight(0))
            }
            fn visit_some<D2>(self, de: D2) -> Result<Weight, D2::Error>
            where
                D2: serde::Deserializer<'de>,
            {
                Weight::deserialize(de)
            }
        }
        de.deserialize_any(WeightVisitor)
    }
}

/// A **total** stated by upstream — a variant's weight or a sheet's `totalWeight` — read
/// with the same tolerance as [`Weight`]: `null`, a float, a negative or a zero must cost
/// the field its value, not the whole catalog its sync. `None` for anything that isn't a
/// positive number (the callers fall back: a weight-0 variant is dropped, a sheet with no
/// total sums its weights), a float truncated to its integer part.
fn tolerant_total<'de, D>(de: D) -> Result<Option<u64>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    struct TotalVisitor;
    impl<'de> serde::de::Visitor<'de> for TotalVisitor {
        type Value = Option<u64>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("a total weight")
        }
        fn visit_u64<E>(self, value: u64) -> Result<Option<u64>, E> {
            Ok((value > 0).then_some(value))
        }
        fn visit_i64<E>(self, value: i64) -> Result<Option<u64>, E> {
            Ok(u64::try_from(value).ok().filter(|&v| v > 0))
        }
        fn visit_f64<E>(self, value: f64) -> Result<Option<u64>, E> {
            Ok((value.is_finite() && value >= 1.0).then(|| value.min(u64::MAX as f64) as u64))
        }
        fn visit_unit<E>(self) -> Result<Option<u64>, E> {
            Ok(None)
        }
        fn visit_none<E>(self) -> Result<Option<u64>, E> {
            Ok(None)
        }
        fn visit_some<D2>(self, de: D2) -> Result<Option<u64>, D2::Error>
        where
            D2: serde::Deserializer<'de>,
        {
            de.deserialize_any(TotalVisitor)
        }
    }
    de.deserialize_any(TotalVisitor)
}

/// [`tolerant_total`] for a field that is a plain `u64` on the struct: anything that isn't
/// a positive number reads as `0`.
fn tolerant_weight<'de, D>(de: D) -> Result<u64, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(tolerant_total(de)?.unwrap_or(0))
}

/// A precon decklist: its boards (each card by `uuid`, with a count + foil flag) plus the
/// metadata the precon browser publishes ([`crate::mtgjson::precons`]) — upstream's
/// category, release date, and the sealed products that ship it.
///
/// Sealed-contents resolution reads `main_board` + `commander` (a deck reference means
/// "this product physically holds these cards"), plus the entries of `tokens` whose printing
/// is a **Secret Lair** token (set `sld`) — a numbered printing of the drop or Secret Lair
/// Commander deck it ships in, with its own collector number and a real price. Any other
/// token on the board (an ordinary precon's, or a generic reprint such as the `VOW`/`STX`/`MKC`
/// tokens in `SLD`'s "Odds and Ends") is an accessory and stays out; the gate is the
/// printing, decided by [`Indexes`]' token bridge, not the deck's type. The side board is the
/// browser's alone.
#[derive(Debug, Deserialize)]
pub struct Deck {
    #[serde(default)]
    pub name: Option<String>,
    /// The set the deck ships with — usually the key it's filed under, but stated per deck
    /// because a few decks are attributed to another set.
    #[serde(default)]
    pub code: Option<String>,
    /// Upstream's category: "Commander Deck", "Secret Lair Drop", "Jumpstart", …
    #[serde(default, rename = "type")]
    pub deck_type: Option<String>,
    /// ISO release date of the deck itself, which can differ from its set's.
    #[serde(default, rename = "releaseDate")]
    pub release_date: Option<String>,
    #[serde(
        default,
        rename = "mainBoard",
        deserialize_with = "main_board_or_empty"
    )]
    pub main_board: Vec<DeckCard>,
    #[serde(
        default,
        rename = "sideBoard",
        deserialize_with = "side_board_or_empty"
    )]
    pub side_board: Vec<DeckCard>,
    #[serde(default, deserialize_with = "commander_or_empty")]
    pub commander: Vec<DeckCard>,
    /// The tokens packed with the deck (`{ uuid, count, isFoil }`, the uuid naming a row in
    /// some set's `tokens[]`). Contents only for a Secret Lair token printing — see the type
    /// doc.
    #[serde(default, deserialize_with = "tokens_or_empty")]
    pub tokens: Vec<DeckCard>,
    /// `uuid`s of the sealed products that contain this deck (resolved to a
    /// `tcgplayerProductId` through the same product index the contents walk uses).
    #[serde(
        default,
        rename = "sealedProductUuids",
        deserialize_with = "null_as_empty"
    )]
    pub sealed_product_uuids: Vec<String>,
}

/// Deserialize a sequence upstream may state as an explicit `null`.
///
/// `#[serde(default)]` only covers an **absent** key — a stated `null` is still a hard
/// type error, and one of those fails the whole ~600 MB document, taking every pass that
/// reads it down together (the contents walk and the precon build share one fetch). 933
/// decks state `"sealedProductUuids": null`, the first of them in `10E`, so without this
/// the parse dies ~3 MB in and the sealed-contents sync never runs either. Same lesson as
/// the Scryfall bulk model: treat every upstream field as optional.
///
/// Silent, because on this field a `null` is routine — warning would cost ~933 lines a tick.
fn null_as_empty<'de, D, T>(de: D) -> Result<Vec<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Ok(Option::<Vec<T>>::deserialize(de)?.unwrap_or_default())
}

/// As [`null_as_empty`], but **warns once per process** the first time it swallows a `null`.
///
/// The boards carry the decklist itself, and upstream states none of them as `null` today.
/// Tolerating it is still the right default — a null board resolves to no cards, and
/// [`super::precons`] already drops a deck that resolves to none, so the blast radius is one
/// missing precon instead of a dead catalog sync. But unlike `sealedProductUuids`, where an
/// empty list is a truthful "no products named", an empty *board* is upstream changing shape
/// under us: the same null would also silently cost that product its `contains` rows in the
/// membership walk. Hence non-fatal **and** visible — once per field, so a wholesale upstream
/// change is one line rather than a five-figure log flood.
fn null_as_empty_warned<'de, D, T>(
    de: D,
    field: &'static str,
    seen: &AtomicBool,
) -> Result<Vec<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    let parsed = Option::<Vec<T>>::deserialize(de)?;
    if parsed.is_none() && !seen.swap(true, Ordering::Relaxed) {
        tracing::warn!(
            field,
            "mtgjson: deck board stated as null; reading it as empty (cards from it are lost)"
        );
    }
    Ok(parsed.unwrap_or_default())
}

static MAIN_BOARD_WAS_NULL: AtomicBool = AtomicBool::new(false);
static SIDE_BOARD_WAS_NULL: AtomicBool = AtomicBool::new(false);
static COMMANDER_WAS_NULL: AtomicBool = AtomicBool::new(false);
static TOKENS_WAS_NULL: AtomicBool = AtomicBool::new(false);

fn main_board_or_empty<'de, D>(de: D) -> Result<Vec<DeckCard>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    null_as_empty_warned(de, "mainBoard", &MAIN_BOARD_WAS_NULL)
}

fn side_board_or_empty<'de, D>(de: D) -> Result<Vec<DeckCard>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    null_as_empty_warned(de, "sideBoard", &SIDE_BOARD_WAS_NULL)
}

fn commander_or_empty<'de, D>(de: D) -> Result<Vec<DeckCard>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    null_as_empty_warned(de, "commander", &COMMANDER_WAS_NULL)
}

/// The `tokens` board is a board like the others — upstream never states it `null` today,
/// and a null one costs a Secret Lair product its token rows — so it warns the same way.
fn tokens_or_empty<'de, D>(de: D) -> Result<Vec<DeckCard>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    null_as_empty_warned(de, "tokens", &TOKENS_WAS_NULL)
}

#[derive(Debug, Deserialize)]
pub struct DeckCard {
    #[serde(default)]
    pub uuid: Option<String>,
    #[serde(default, rename = "isFoil")]
    pub is_foil: bool,
    /// Copies of the printing on that board. Absent reads as one (membership resolution
    /// ignores it entirely — a card is in the deck or it isn't).
    #[serde(default)]
    pub count: Option<i32>,
}

// ---------- Pure resolution: contents -> per-card membership rows ----------

/// One resolved membership: a sealed product (by TCGplayer product id) contains / can
/// yield / may yield a card (by Scryfall id), in a given finish. External-id-keyed so
/// the DB layer resolves both sides to internal ids.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RawMembership {
    pub tcgplayer_product_id: String,
    pub scryfall_id: String,
    pub membership: &'static str,
    pub foil: bool,
    /// The **top-level** `sealed` component this membership was inherited through — the
    /// same display name the composition row for that component carries, so the handler
    /// can match the two — or `None` for the product's own direct contents. Deeper hops
    /// keep the top-level attribution: what the reader sees in "what's in the box" is the
    /// outermost component, so that's what a card is filed under.
    pub component: Option<String>,
}

/// Guards a runaway `sealed` recursion (a box of boxes of …). Real chains are 2–3 deep.
/// Shared with [`super::boosters`]'s pack walk, which follows the same references.
pub(super) const MAX_SEALED_DEPTH: usize = 8;

/// One resolved composition line item: a sealed product (by TCGplayer product id) holds
/// `quantity` of a component. A `sealed` component may link to a sub-product
/// (`child_tcgplayer_product_id`); a `card` component may link to a card
/// (`child_scryfall_id`); `deck` / `other` are textual. External-id-keyed so the DB layer
/// resolves the links to internal ids. Emitted in **display order** per product (the Vec's
/// order); the ingest assigns the stored `position` from the resolved internal product id,
/// so it stays collision-free even if two `sealedProduct` entries share a TCGplayer id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawComponent {
    pub tcgplayer_product_id: String,
    /// One of [`ComponentKind`]'s string values.
    pub kind: &'static str,
    pub name: String,
    pub quantity: i32,
    pub child_tcgplayer_product_id: Option<String>,
    pub child_scryfall_id: Option<String>,
}

/// Resolve every sealed product's contents into deduplicated per-card membership rows.
///
/// - `contents.card` and precon `contents.deck` cards -> `contains`.
/// - `contents.pack` booster-sheet cards -> `booster` (a probabilistic pull).
/// - `contents.variable` options (whatever their inner type) -> `variable` (may be in).
/// - `contents.sealed` -> recurse into the referenced sub-product, attributing its
///   leaves to the *outer* product (so a booster box's packs count as the box's cards).
///
/// Cards are resolved to a Scryfall id via a `uuid -> scryfallId` map (booster/deck
/// refs, which name cards by `uuid`) or a `(set, number) -> scryfallId` map (direct card
/// refs that carry only set + collector number). A product with no
/// `tcgplayerProductId`, or a card that resolves to no Scryfall id, is skipped.
#[cfg(test)]
pub fn build_memberships(all: &AllPrintings) -> Vec<RawMembership> {
    memberships_from(all, &Indexes::build(all))
        .into_iter()
        .collect()
}

/// Resolve every sealed product's **structural composition** into ordered component rows —
/// the "what's in the box" line items ([`RawComponent`]). Unlike [`build_memberships`]
/// (which recurses the whole tree down to cards), this lists each product's *direct*
/// components in a stable display order: nested packs/boxes (`sealed`) first, then precon
/// decks, then fixed promo cards, then physical extras (`other`) — `contents.pack` and
/// `contents.variable` are left to card resolution.
///
/// A `sealed` component's `uuid` resolves to the sub-product's `tcgplayerProductId` (the
/// link target); a `card` component resolves to a Scryfall id the same way card resolution
/// does. A product with no `tcgplayerProductId` or no `contents` contributes nothing; an
/// unresolved link is kept as text (the line item still carries name + quantity).
#[cfg(test)]
pub fn build_compositions(all: &AllPrintings) -> Vec<RawComponent> {
    compositions_from(all, &Indexes::build(all))
}

/// The membership walk over a prebuilt [`Indexes`] (see [`build_memberships`]). Returns
/// the dedup set itself rather than collecting it into a `Vec`: the collect briefly held
/// the ~million-row table and its full copy side by side, on the sync path that has to
/// fit a 1 GB instance (the caller iterates and then consumes the set anyway).
pub(super) fn memberships_from(all: &AllPrintings, idx: &Indexes) -> HashSet<RawMembership> {
    let resolver = Resolver { idx };
    let mut out: HashSet<RawMembership> = HashSet::new();
    for data in all.data.values() {
        for product in &data.sealed_product {
            let Some(tcg_id) = product.identifiers.tcgplayer_product_id.as_deref() else {
                continue;
            };
            if let Some(contents) = &product.contents {
                let mut visited: HashSet<String> = HashSet::new();
                resolver.walk_inner(tcg_id, contents, None, None, &mut visited, 0, &mut out);
            }
        }
    }
    out
}

/// The composition walk over a prebuilt [`Indexes`] (see [`build_compositions`]).
pub(super) fn compositions_from(all: &AllPrintings, idx: &Indexes) -> Vec<RawComponent> {
    let mut out: Vec<RawComponent> = Vec::new();
    for data in all.data.values() {
        for product in &data.sealed_product {
            let Some(tcg_id) = product.identifiers.tcgplayer_product_id.as_deref() else {
                continue;
            };
            let Some(contents) = &product.contents else {
                continue;
            };
            // Nested packs/boxes: the headline items, linked to the sub-product by uuid.
            for sr in &contents.sealed {
                let child = sr.uuid.as_deref().and_then(|uuid| {
                    idx.product_by_uuid
                        .get(uuid)
                        .and_then(|p| p.identifiers.tcgplayer_product_id.clone())
                });
                let name = sr.name.clone().unwrap_or_default();
                push_component(
                    &mut out,
                    tcg_id,
                    ComponentKind::Sealed,
                    name,
                    sr.count.unwrap_or(1),
                    child,
                    None,
                );
            }
            // Preconstructed decks (textual — the deck's cards are in `sealed_contents`).
            for dr in &contents.deck {
                if let Some(name) = dr.name.clone() {
                    push_component(&mut out, tcg_id, ComponentKind::Deck, name, 1, None, None);
                }
            }
            // Fixed promo cards, linked to the card when it resolves.
            for cr in &contents.card {
                let child_card = idx.card_ref(cr).map(str::to_string);
                push_component(
                    &mut out,
                    tcg_id,
                    ComponentKind::Card,
                    cr.name.clone().unwrap_or_default(),
                    1,
                    None,
                    child_card,
                );
            }
            // Physical extras (spindown, storage box, land packs, …) — textual.
            for or in &contents.other {
                if let Some(name) = or.name.clone() {
                    push_component(&mut out, tcg_id, ComponentKind::Other, name, 1, None, None);
                }
            }
        }
    }
    out
}

/// Append one composition line item (in emission = display order). `quantity` is clamped to
/// `>= 1` (a missing/zero count reads as one).
fn push_component(
    out: &mut Vec<RawComponent>,
    tcg_id: &str,
    kind: ComponentKind,
    name: String,
    quantity: i32,
    child_product: Option<String>,
    child_card: Option<String>,
) {
    out.push(RawComponent {
        tcgplayer_product_id: tcg_id.to_string(),
        kind: kind.as_str(),
        name,
        quantity: quantity.max(1),
        child_tcgplayer_product_id: child_product,
        child_scryfall_id: child_card,
    });
}

/// Lookups built once over the parsed document, shared by the card-membership walk, the
/// composition builder, and the precon builder ([`super::precons`]): sets by lowercased
/// code, `uuid` / `(set, number)` -> Scryfall id, and sealed-product `uuid` -> the product
/// it names.
///
/// Building it walks every card in `AllPrintings` (~115k cards across ~870 sets), so
/// [`super::ingest`] builds **one** and lends it to all three passes rather than each
/// pass building its own.
pub(super) struct Indexes<'a> {
    sets: HashMap<String, &'a SetData>,
    uuid_to_scryfall: HashMap<&'a str, &'a str>,
    setnum_to_scryfall: HashMap<(String, String), &'a str>,
    /// **Secret Lair** token `uuid` -> Scryfall id: only token printings whose `setCode` is
    /// [`sld::SET_CODE`] enter it, so it is the gate as well as the bridge. Consulted, after
    /// the card bridge, by a deck's `tokens` board ([`Resolver::deck_cards`]) and a direct
    /// `card` reference's uuid ([`Self::card_ref`]) — never by booster sheets or the precon
    /// builder ([`Self::scryfall_by_uuid`] stays card-only), and with no `(set, number)`
    /// entry. Kept apart from `uuid_to_scryfall` so a token can never shadow a card. Only
    /// Secret Lair tokens, because those are headline cards of the product; elsewhere in
    /// `AllPrintings` 28 direct refs name generic tokens (AFR/CLB dungeons and Initiative,
    /// prerelease-kit Wolves, Day // Night) and Secret Lair Commander decks carry generic
    /// other-set tokens too — accessories, not contents.
    sl_token_uuid_to_scryfall: HashMap<&'a str, &'a str>,
    product_by_uuid: HashMap<&'a str, &'a SealedProduct>,
}

impl<'a> Indexes<'a> {
    pub(super) fn build(all: &'a AllPrintings) -> Self {
        // Index sets by lowercased code (data keys are uppercase; refs are lowercase).
        let sets: HashMap<String, &SetData> = all
            .data
            .iter()
            .map(|(code, data)| (code.to_lowercase(), data))
            .collect();

        // uuid -> scryfallId and (set_lower, number) -> scryfallId, over every card.
        let mut uuid_to_scryfall: HashMap<&str, &str> = HashMap::new();
        let mut setnum_to_scryfall: HashMap<(String, String), &str> = HashMap::new();
        for data in all.data.values() {
            for card in &data.cards {
                let Some(scryfall) = card.identifiers.scryfall_id.as_deref() else {
                    continue;
                };
                if let Some(uuid) = card.uuid.as_deref() {
                    uuid_to_scryfall.insert(uuid, scryfall);
                }
                if let (Some(set), Some(number)) = (&card.set_code, &card.number) {
                    setnum_to_scryfall.insert((set.to_lowercase(), number.clone()), scryfall);
                }
            }
        }

        // Secret Lair token uuid -> scryfallId, uuid-only and in its own map (see the field
        // doc). The token's own `setCode` decides, not the set it's filed under.
        let mut sl_token_uuid_to_scryfall: HashMap<&str, &str> = HashMap::new();
        for data in all.data.values() {
            for token in &data.tokens {
                let is_secret_lair = token
                    .set_code
                    .as_deref()
                    .is_some_and(|set| set.eq_ignore_ascii_case(sld::SET_CODE));
                if !is_secret_lair {
                    continue;
                }
                if let (Some(uuid), Some(scryfall)) = (
                    token.uuid.as_deref(),
                    token.identifiers.scryfall_id.as_deref(),
                ) {
                    sl_token_uuid_to_scryfall.insert(uuid, scryfall);
                }
            }
        }

        // uuid -> the sealed product it names, for `sealed` recursion / child links.
        let mut product_by_uuid: HashMap<&str, &SealedProduct> = HashMap::new();
        for data in all.data.values() {
            for product in &data.sealed_product {
                if let Some(uuid) = product.uuid.as_deref() {
                    product_by_uuid.insert(uuid, product);
                }
            }
        }

        Indexes {
            sets,
            uuid_to_scryfall,
            setnum_to_scryfall,
            sl_token_uuid_to_scryfall,
            product_by_uuid,
        }
    }

    /// Resolve a `uuid` that may name a card **or** a Secret Lair token: the card bridge
    /// always wins, else the Secret Lair token bridge. A non-Secret-Lair token resolves to
    /// nothing.
    fn scryfall_by_card_or_sl_token(&self, uuid: &str) -> Option<&'a str> {
        self.uuid_to_scryfall
            .get(uuid)
            .or_else(|| self.sl_token_uuid_to_scryfall.get(uuid))
            .copied()
    }

    /// Resolve a card `uuid` to its Scryfall id — the bridge every board / booster-sheet
    /// reference crosses, since those name cards by `uuid` alone.
    pub(super) fn scryfall_by_uuid(&self, uuid: &str) -> Option<&str> {
        self.uuid_to_scryfall.get(uuid).copied()
    }

    /// The set filed under a code, matched case-insensitively (the document keys sets
    /// uppercase while every content reference names them lowercase). The booster
    /// configurations [`super::boosters`] reads hang off it.
    pub(super) fn set(&self, code: &str) -> Option<&'a SetData> {
        self.sets.get(&code.to_lowercase()).copied()
    }

    /// Resolve a sealed product `uuid` to the product it names — the `sealed` recursion's
    /// hop, shared with [`super::boosters`]'s pack walk.
    pub(super) fn product(&self, uuid: &str) -> Option<&'a SealedProduct> {
        self.product_by_uuid.get(uuid).copied()
    }

    /// Resolve a sealed product `uuid` to its TCGplayer product id (the join onto our
    /// `products` table), when the product it names carries one.
    pub(super) fn product_tcg_id(&self, uuid: &str) -> Option<&str> {
        self.product_by_uuid
            .get(uuid)
            .and_then(|p| p.identifiers.tcgplayer_product_id.as_deref())
    }

    /// Resolve a direct card reference to a Scryfall id: by `uuid` (a card, else a Secret
    /// Lair token — e.g. the Garfield Lasagna Food token product, whose only content is SLD
    /// #918), else by `(set, number)`, which stays card-only.
    fn card_ref(&self, cr: &ContentCard) -> Option<&str> {
        if let Some(uuid) = cr.uuid.as_deref()
            && let Some(scryfall) = self.scryfall_by_card_or_sl_token(uuid)
        {
            return Some(scryfall);
        }
        if let (Some(set), Some(number)) = (&cr.set, &cr.number)
            && let Some(&scryfall) = self
                .setnum_to_scryfall
                .get(&(set.to_lowercase(), number.clone()))
        {
            return Some(scryfall);
        }
        None
    }
}

/// Borrows the shared [`Indexes`] for the recursive card-membership walk.
struct Resolver<'a> {
    idx: &'a Indexes<'a>,
}

impl Resolver<'_> {
    /// Push a membership row (deduped by the output set).
    fn push(
        &self,
        tcg_id: &str,
        scryfall: &str,
        membership: Membership,
        foil: bool,
        component: Option<&str>,
        out: &mut HashSet<RawMembership>,
    ) {
        out.insert(RawMembership {
            tcgplayer_product_id: tcg_id.to_string(),
            scryfall_id: scryfall.to_string(),
            membership: membership.as_str(),
            foil,
            component: component.map(str::to_string),
        });
    }

    /// Resolve a deck reference to `(scryfall_id, is_foil)` for its main-board + commander
    /// cards, plus the Secret Lair token printings on its `tokens` board (whatever the deck's
    /// type; any other token is an accessory — see [`Deck`]). Unresolvable uuids are dropped.
    fn deck_cards(&self, dr: &ContentDeck) -> Vec<(&str, bool)> {
        let (Some(set_code), Some(name)) = (&dr.set, &dr.name) else {
            return Vec::new();
        };
        let Some(set) = self.idx.sets.get(&set_code.to_lowercase()) else {
            return Vec::new();
        };
        let Some(deck) = set
            .decks
            .iter()
            .find(|d| d.name.as_deref() == Some(name.as_str()))
        else {
            return Vec::new();
        };
        let mut cards: Vec<(&str, bool)> = deck
            .main_board
            .iter()
            .chain(deck.commander.iter())
            .filter_map(|dc| {
                let scryfall = self.idx.scryfall_by_uuid(dc.uuid.as_deref()?)?;
                Some((scryfall, dc.is_foil))
            })
            .collect();
        cards.extend(deck.tokens.iter().filter_map(|dc| {
            let scryfall = self.idx.scryfall_by_card_or_sl_token(dc.uuid.as_deref()?)?;
            Some((scryfall, dc.is_foil))
        }));
        cards
    }

    /// Resolve a booster-pack reference to `(card_uuid, sheet_is_foil)` for every card on
    /// any sheet the pack draws from.
    fn pack_cards(&self, pr: &ContentPack) -> Vec<(&str, bool)> {
        let (Some(set_code), Some(code)) = (&pr.set, &pr.code) else {
            return Vec::new();
        };
        let Some(set) = self.idx.sets.get(&set_code.to_lowercase()) else {
            return Vec::new();
        };
        let Some(config) = set.booster.get(code) else {
            return Vec::new();
        };
        let mut cards = Vec::new();
        for sheet in config.sheets.values() {
            for (uuid, _weight) in &sheet.cards {
                cards.push((&**uuid, sheet.foil));
            }
        }
        cards
    }

    /// Walk a product's contents, emitting membership rows. `membership_override` (set
    /// inside a `variable` config) forces every emitted row to `variable`. `component` is
    /// the top-level `sealed` component this branch was entered through (attribution for
    /// every row it yields; `None` at the product's own level). `visited` holds the
    /// sealed-product uuids already expanded on this branch (cycle guard).
    #[allow(clippy::too_many_arguments)]
    fn walk_inner(
        &self,
        tcg_id: &str,
        contents: &Contents,
        membership_override: Option<Membership>,
        component: Option<&str>,
        visited: &mut HashSet<String>,
        depth: usize,
        out: &mut HashSet<RawMembership>,
    ) {
        // Directly-named cards: definitely in (unless inside a variable option).
        for cr in &contents.card {
            if let Some(scryfall) = self.idx.card_ref(cr) {
                let membership = membership_override.unwrap_or(Membership::Contains);
                self.push(tcg_id, scryfall, membership, cr.foil, component, out);
            }
        }
        // Precon decks: every deck card is definitely in.
        for dr in &contents.deck {
            for (scryfall, is_foil) in self.deck_cards(dr) {
                let membership = membership_override.unwrap_or(Membership::Contains);
                self.push(tcg_id, scryfall, membership, is_foil, component, out);
            }
        }
        // Booster packs: every sheet card can be pulled.
        for pr in &contents.pack {
            for (uuid, foil) in self.pack_cards(pr) {
                if let Some(&scryfall) = self.idx.uuid_to_scryfall.get(uuid) {
                    let membership = membership_override.unwrap_or(Membership::Booster);
                    self.push(tcg_id, scryfall, membership, foil, component, out);
                }
            }
        }
        // Variable configs: everything inside is only *maybe* in the product. Build an
        // owned Contents view over the config's members (their vecs are tiny) and walk it
        // with the `variable` override.
        for vr in &contents.variable {
            for config in &vr.configs {
                let view = Contents {
                    card: config.card.iter().map(clone_content_card).collect(),
                    deck: config.deck.iter().map(clone_content_deck).collect(),
                    pack: config.pack.iter().map(clone_content_pack).collect(),
                    sealed: Vec::new(),
                    variable: Vec::new(),
                    other: Vec::new(),
                };
                self.walk_inner(
                    tcg_id,
                    &view,
                    Some(Membership::Variable),
                    component,
                    visited,
                    depth,
                    out,
                );
            }
        }
        // Nested sealed products: recurse, attributing leaves to the outer product — and,
        // for display grouping, to the **top-level** component they came through: the first
        // hop names the attribution (the box row the reader sees), deeper hops keep it. A
        // nameless reference attributes nothing rather than minting an unnameable section.
        if depth < MAX_SEALED_DEPTH {
            for sr in &contents.sealed {
                let Some(uuid) = sr.uuid.as_deref() else {
                    continue;
                };
                if !visited.insert(uuid.to_string()) {
                    continue; // cycle guard
                }
                if let Some(sub) = self.idx.product_by_uuid.get(uuid)
                    && let Some(sub_contents) = &sub.contents
                {
                    let hop = sr.name.as_deref().filter(|name| !name.is_empty());
                    self.walk_inner(
                        tcg_id,
                        sub_contents,
                        membership_override,
                        component.or(hop),
                        visited,
                        depth + 1,
                        out,
                    );
                }
            }
        }
    }
}

// The `variable` walk needs an owned `Contents` view over a config's members; these
// clone the small ref structs into it (they carry no heavy data).
fn clone_content_card(c: &ContentCard) -> ContentCard {
    ContentCard {
        uuid: c.uuid.clone(),
        set: c.set.clone(),
        number: c.number.clone(),
        foil: c.foil,
        name: c.name.clone(),
    }
}
fn clone_content_deck(d: &ContentDeck) -> ContentDeck {
    ContentDeck {
        name: d.name.clone(),
        set: d.set.clone(),
    }
}
fn clone_content_pack(p: &ContentPack) -> ContentPack {
    ContentPack {
        code: p.code.clone(),
        set: p.set.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A synthetic AllPrintings exercising all five content categories: a direct promo
    /// card (`contains`), a precon deck (`contains`), a booster pack (`booster`), a
    /// variable option (`may`/`variable`), and a nested `sealed` box that yields its
    /// packs' cards as `booster`.
    fn fixture() -> AllPrintings {
        let json = serde_json::json!({
            "meta": { "version": "5.3.0+x", "date": "2026-07-03" },
            "data": {
                "SET": {
                    "cards": [
                        { "uuid": "u-alpha", "number": "1", "setCode": "SET",
                          "identifiers": { "scryfallId": "sf-alpha" } },
                        { "uuid": "u-beta", "number": "2", "setCode": "SET",
                          "identifiers": { "scryfallId": "sf-beta" } },
                        { "uuid": "u-promo", "number": "300", "setCode": "SET",
                          "identifiers": { "scryfallId": "sf-promo" } },
                        { "uuid": "u-rare", "number": "10", "setCode": "SET",
                          "identifiers": { "scryfallId": "sf-rare" } }
                    ],
                    "booster": {
                        "draft": {
                            "sheets": {
                                "common": { "foil": false, "cards": { "u-alpha": 1, "u-beta": 1 } },
                                "foilRare": { "foil": true, "cards": { "u-rare": 1 } }
                            }
                        }
                    },
                    "decks": [
                        { "name": "Precon A", "code": "SET",
                          "mainBoard": [ { "count": 1, "uuid": "u-alpha", "isFoil": false } ],
                          "commander": [ { "count": 1, "uuid": "u-promo", "isFoil": true } ] }
                    ],
                    "sealedProduct": [
                        { "uuid": "p-pack", "identifiers": { "tcgplayerProductId": "1001" },
                          "contents": { "pack": [ { "code": "draft", "set": "set" } ] } },
                        { "uuid": "p-box", "identifiers": { "tcgplayerProductId": "1002" },
                          "contents": { "sealed": [
                              { "uuid": "p-pack", "count": 36, "name": "Draft Booster Pack" }
                          ] } },
                        { "uuid": "p-deck", "identifiers": { "tcgplayerProductId": "1003" },
                          "contents": { "deck": [ { "name": "Precon A", "set": "set" } ] } },
                        { "uuid": "p-bundle", "identifiers": { "tcgplayerProductId": "1004" },
                          "contents": {
                              "card": [ { "set": "set", "number": "300", "foil": true, "name": "Foil Promo" } ],
                              "other": [ { "name": "Spindown" }, { "name": "Storage Box" } ]
                          } },
                        { "uuid": "p-sld", "identifiers": { "tcgplayerProductId": "1005" },
                          "contents": { "variable": [ { "configs": [
                              { "card": [ { "uuid": "u-promo", "foil": true } ] }
                          ] } ] } },
                        { "uuid": "p-noid", "contents": { "card": [ { "uuid": "u-alpha" } ] } }
                    ]
                }
            }
        });
        serde_json::from_value(json).expect("fixture parses")
    }

    fn has(rows: &[RawMembership], tcg: &str, sf: &str, m: &str, foil: bool) -> bool {
        rows.iter().any(|r| {
            r.tcgplayer_product_id == tcg
                && r.scryfall_id == sf
                && r.membership == m
                && r.foil == foil
        })
    }

    #[test]
    fn pack_yields_booster_rows_with_per_sheet_foil() {
        let rows = build_memberships(&fixture());
        // The draft pack (1001) can yield the two common (non-foil) + the rare (foil).
        assert!(has(&rows, "1001", "sf-alpha", "booster", false));
        assert!(has(&rows, "1001", "sf-beta", "booster", false));
        assert!(has(&rows, "1001", "sf-rare", "booster", true));
    }

    /// The booster shape the odds are read off: the variants with their weights, the
    /// sheets with their flags and per-card weights, and upstream's totals. `contents` and
    /// `cards` are both JSON objects, so both arrive as ordered entry lists.
    #[test]
    fn booster_config_parses_variants_sheets_and_weights() {
        let config: BoosterConfig = serde_json::from_str(
            r#"{
                "name": "Play Booster",
                "boosters": [
                    { "contents": { "common": 6, "rareMythic": 1 }, "weight": 3 },
                    { "contents": { "common": 5, "rareMythic": 1, "list": 1 }, "weight": 1 }
                ],
                "boostersTotalWeight": 4,
                "sheets": {
                    "common": { "balanceColors": true, "foil": false, "totalWeight": 101,
                                "cards": { "u-a": 1, "u-b": 100 } },
                    "foil": { "foil": true, "allowDuplicates": true, "totalWeight": 3600,
                              "cards": { "u-c": 12 } },
                    "land": { "fixed": true, "totalWeight": 1, "cards": { "u-d": 1 } }
                }
            }"#,
        )
        .expect("the booster shape parses");

        assert_eq!(config.name.as_deref(), Some("Play Booster"));
        assert_eq!(config.boosters.len(), 2);
        assert_eq!(config.boosters[0].weight, 3);
        let mut first: Vec<(String, u32)> = config.boosters[0]
            .contents
            .iter()
            .map(|(name, count)| (name.to_string(), *count))
            .collect();
        first.sort();
        assert_eq!(
            first,
            vec![("common".to_string(), 6), ("rareMythic".to_string(), 1)]
        );

        let common = config.sheets.get("common").expect("the common sheet");
        assert!(common.balance_colors && !common.foil && !common.fixed);
        assert_eq!(common.total_weight, Some(101));
        let mut cards: Vec<(String, u32)> = common
            .cards
            .iter()
            .map(|(uuid, weight)| (uuid.to_string(), *weight))
            .collect();
        cards.sort();
        assert_eq!(
            cards,
            vec![("u-a".to_string(), 1), ("u-b".to_string(), 100)]
        );
        assert!(config.sheets["foil"].foil && config.sheets["foil"].allow_duplicates);
        assert!(config.sheets["land"].fixed);
    }

    /// Every booster field stays optional: a configuration may state only sheets (no
    /// `boosters`, no `name`, no `totalWeight`), a sheet's `cards` may be an empty object,
    /// and a stated `null` list must read as empty rather than fail the ~600 MB document.
    #[test]
    fn booster_config_tolerates_missing_and_empty_shapes() {
        let config: BoosterConfig =
            serde_json::from_str(r#"{ "sheets": { "empty": { "cards": {} } } }"#)
                .expect("a sheets-only configuration parses");
        assert!(config.name.is_none());
        assert!(config.boosters.is_empty());
        let sheet = config.sheets.get("empty").expect("the empty sheet");
        assert!(sheet.cards.is_empty());
        assert_eq!(sheet.total_weight, None);
        assert!(!sheet.foil && !sheet.fixed && !sheet.allow_duplicates && !sheet.balance_colors);

        let bare: BoosterConfig = serde_json::from_str("{}").expect("an empty object parses");
        assert!(bare.sheets.is_empty() && bare.boosters.is_empty());

        let nulled: BoosterConfig =
            serde_json::from_str(r#"{ "boosters": null }"#).expect("a stated null list parses");
        assert!(nulled.boosters.is_empty());

        // A variant with neither key still parses (no slots, weight 0 — dropped later).
        let variant: BoosterVariant = serde_json::from_str("{}").expect("a bare variant parses");
        assert!(variant.contents.is_empty());
        assert_eq!(variant.weight, 0);
    }

    /// A weight is clamped rather than fatal: the document is third-party and parsed
    /// all-or-nothing, so one entry stated as `null`, a float, or a negative costs that
    /// entry its weight — not the whole catalog its sync.
    #[test]
    fn sheet_weights_are_clamped_not_fatal() {
        let sheet: Sheet = serde_json::from_str(
            r#"{ "cards": { "u-null": null, "u-neg": -5, "u-float": 2.9, "u-huge": 5000000000 } }"#,
        )
        .expect("odd weights must not fail the document");
        let weights: HashMap<String, u32> = sheet
            .cards
            .iter()
            .map(|(uuid, weight)| (uuid.to_string(), *weight))
            .collect();
        assert_eq!(weights["u-null"], 0);
        assert_eq!(weights["u-neg"], 0);
        assert_eq!(weights["u-float"], 2);
        assert_eq!(weights["u-huge"], u32::MAX, "an absurd weight saturates");
    }

    /// The same tolerance for the two totals beside the card weights: a variant's `weight`
    /// and a sheet's `totalWeight` were the only booster numbers still parsed as strict
    /// integers, so one upstream `null` or float there would have failed the whole document
    /// — and every pass that shares its parse.
    #[test]
    fn variant_and_sheet_totals_are_tolerant_not_fatal() {
        let config: BoosterConfig = serde_json::from_str(
            r#"{
                "boosters": [
                    { "contents": { "a": 1 }, "weight": null },
                    { "contents": { "a": 1 }, "weight": 3.0 },
                    { "contents": { "a": 1 }, "weight": -2 },
                    { "contents": { "a": 1 }, "weight": 7 }
                ],
                "sheets": {
                    "f": { "cards": { "u": 1 }, "totalWeight": 3600.0 },
                    "n": { "cards": { "u": 1 }, "totalWeight": null },
                    "z": { "cards": { "u": 1 }, "totalWeight": 0 },
                    "neg": { "cards": { "u": 1 }, "totalWeight": -4 },
                    "ok": { "cards": { "u": 1 }, "totalWeight": 12 }
                }
            }"#,
        )
        .expect("odd totals must not fail the document");
        let weights: Vec<u64> = config.boosters.iter().map(|v| v.weight).collect();
        assert_eq!(weights, vec![0, 3, 0, 7]);
        assert_eq!(config.sheets["f"].total_weight, Some(3600));
        assert_eq!(config.sheets["n"].total_weight, None);
        assert_eq!(
            config.sheets["z"].total_weight, None,
            "a zero total is no total"
        );
        assert_eq!(config.sheets["neg"].total_weight, None);
        assert_eq!(config.sheets["ok"].total_weight, Some(12));
    }

    #[test]
    fn sealed_box_inherits_its_packs_cards() {
        let rows = build_memberships(&fixture());
        // The box (1002) contains the pack, so its cards can be pulled from the box too.
        assert!(has(&rows, "1002", "sf-alpha", "booster", false));
        assert!(has(&rows, "1002", "sf-rare", "booster", true));
    }

    /// Rows inherited through a `sealed` reference are attributed to that component (by
    /// its display name — the same string the composition row carries), while a product's
    /// own rows carry none; the attribution survives deeper nesting as the **top-level**
    /// hop's name, matching the box line item the reader actually sees.
    #[test]
    fn sealed_recursion_attributes_rows_to_the_top_level_component() {
        let rows = build_memberships(&fixture());
        // The box's inherited pool names the pack line item it came through…
        assert!(rows.iter().any(|r| r.tcgplayer_product_id == "1002"
            && r.scryfall_id == "sf-alpha"
            && r.component.as_deref() == Some("Draft Booster Pack")));
        // …while the pack's own pool is unattributed.
        assert!(rows.iter().any(|r| r.tcgplayer_product_id == "1001"
            && r.scryfall_id == "sf-alpha"
            && r.component.is_none()));

        // Two levels down: a case wrapping the box attributes the pack's cards to the
        // *box* line item (its own top-level hop), not the pack.
        let json = serde_json::json!({
            "data": { "SET": {
                "cards": [
                    { "uuid": "u-a", "number": "1", "setCode": "SET",
                      "identifiers": { "scryfallId": "sf-a" } }
                ],
                "booster": {
                    "draft": { "sheets": {
                        "common": { "foil": false, "cards": { "u-a": 1 } }
                    } }
                },
                "sealedProduct": [
                    { "uuid": "p-pack", "identifiers": { "tcgplayerProductId": "1" },
                      "contents": { "pack": [ { "code": "draft", "set": "set" } ] } },
                    { "uuid": "p-box", "identifiers": { "tcgplayerProductId": "2" },
                      "contents": { "sealed": [
                          { "uuid": "p-pack", "count": 36, "name": "Draft Booster Pack" }
                      ] } },
                    { "uuid": "p-case", "identifiers": { "tcgplayerProductId": "3" },
                      "contents": { "sealed": [
                          { "uuid": "p-box", "count": 6, "name": "Draft Booster Box" }
                      ] } }
                ]
            } }
        });
        let all: AllPrintings = serde_json::from_value(json).expect("fixture parses");
        let rows = build_memberships(&all);
        assert!(rows.iter().any(|r| r.tcgplayer_product_id == "3"
            && r.scryfall_id == "sf-a"
            && r.component.as_deref() == Some("Draft Booster Box")));
    }

    #[test]
    fn deck_cards_are_contains() {
        let rows = build_memberships(&fixture());
        // Precon deck (1003): the main-board card + the foil commander are definitely in.
        assert!(has(&rows, "1003", "sf-alpha", "contains", false));
        assert!(has(&rows, "1003", "sf-promo", "contains", true));
    }

    /// Secret Lair products beside an ordinary precon — the real shapes of `SLD.json` /
    /// `AllPrintings`: token printings live in a set's `tokens[]`, not `cards[]`; a deck
    /// lists them on its `tokens` board (the foil edition states `isFoil: true`, the
    /// non-foil one omits the key); a product can also name a token directly in
    /// `contents.card`. `SLD` Commander decks carry numbered `SLD` tokens **and** generic
    /// other-set ones (`XYZ` here, like "Odds and Ends"' `VOW`/`STX`/`MKC` tokens).
    fn token_fixture() -> AllPrintings {
        let json = serde_json::json!({
            "data": {
                "SLD": {
                    "cards": [
                        { "uuid": "u-card", "number": "1608", "setCode": "SLD",
                          "identifiers": { "scryfallId": "sf-card" } },
                        { "uuid": "u-sl-cmdr", "number": "900", "setCode": "SLD",
                          "identifiers": { "scryfallId": "sf-sl-cmdr" } }
                    ],
                    "tokens": [
                        { "uuid": "u-wolf", "number": "1613", "setCode": "SLD",
                          "identifiers": { "scryfallId": "sf-wolf" } },
                        { "uuid": "u-shifter", "number": "1906", "setCode": "SLD",
                          "identifiers": { "scryfallId": "sf-shifter" } },
                        { "uuid": "u-food", "number": "918", "setCode": "SLD",
                          "identifiers": { "scryfallId": "sf-food" } },
                        { "uuid": "u-elf", "number": "7168", "setCode": "SLD",
                          "identifiers": { "scryfallId": "sf-elf" } }
                    ],
                    "decks": [
                        { "name": "Featuring: Not a Wolf", "type": "Secret Lair Drop",
                          "mainBoard": [ { "count": 1, "uuid": "u-card" } ],
                          "tokens": [ { "count": 1, "uuid": "u-wolf" } ] },
                        { "name": "Featuring: Not a Wolf Foil Edition", "type": "Secret Lair Drop",
                          "mainBoard": [ { "count": 1, "uuid": "u-card", "isFoil": true } ],
                          "tokens": [ { "count": 1, "uuid": "u-wolf", "isFoil": true } ] },
                        { "name": "Everyone's Invited!", "type": "Commander Deck", "code": "SLD",
                          "commander": [ { "count": 1, "uuid": "u-sl-cmdr" } ],
                          "tokens": [ { "count": 1, "uuid": "u-shifter", "isFoil": true },
                                      { "count": 1, "uuid": "u-generic" } ] }
                    ],
                    "sealedProduct": [
                        { "uuid": "p-wolf", "identifiers": { "tcgplayerProductId": "556834" },
                          "contents": { "deck": [ { "name": "Featuring: Not a Wolf", "set": "sld" } ] } },
                        { "uuid": "p-wolf-foil", "identifiers": { "tcgplayerProductId": "556833" },
                          "contents": { "deck": [
                              { "name": "Featuring: Not a Wolf Foil Edition", "set": "sld" }
                          ] } },
                        { "uuid": "p-sl-cmdr", "identifiers": { "tcgplayerProductId": "631564" },
                          "contents": { "deck": [ { "name": "Everyone's Invited!", "set": "sld" } ] } },
                        { "uuid": "p-food", "identifiers": { "tcgplayerProductId": "710672" },
                          "contents": { "card": [
                              { "uuid": "u-food", "set": "sld", "number": "918", "foil": true,
                                "name": "Food" }
                          ] } },
                        { "uuid": "p-elf", "identifiers": { "tcgplayerProductId": "704918" },
                          "contents": { "variable": [ { "configs": [
                              { "card": [ { "uuid": "u-elf", "foil": true } ] }
                          ] } ] } },
                        { "uuid": "p-drop-variable", "identifiers": { "tcgplayerProductId": "880" },
                          "contents": { "variable": [ { "configs": [
                              { "deck": [ { "name": "Featuring: Not a Wolf", "set": "sld" } ] }
                          ] } ] } }
                    ]
                },
                "SLC": {
                    "decks": [
                        { "name": "Countdown Drop", "type": "Secret Lair Drop", "code": "SLC",
                          "tokens": [ { "count": 1, "uuid": "u-wolf" } ] }
                    ],
                    "sealedProduct": [
                        { "uuid": "p-slc", "identifiers": { "tcgplayerProductId": "990" },
                          "contents": { "deck": [ { "name": "Countdown Drop", "set": "slc" } ] } }
                    ]
                },
                "XYZ": {
                    "cards": [
                        { "uuid": "u-cmdr", "number": "1", "setCode": "XYZ",
                          "identifiers": { "scryfallId": "sf-cmdr" } }
                    ],
                    "tokens": [
                        { "uuid": "u-generic", "number": "6", "setCode": "XYZ",
                          "identifiers": { "scryfallId": "sf-generic" } },
                        { "uuid": "u-dungeon", "number": "20", "setCode": "XYZ",
                          "identifiers": { "scryfallId": "sf-dungeon" } }
                    ],
                    "decks": [
                        { "name": "Some Commander Deck", "type": "Commander Deck",
                          "commander": [ { "count": 1, "uuid": "u-cmdr" } ],
                          "tokens": [ { "count": 2, "uuid": "u-generic" } ] }
                    ],
                    "sealedProduct": [
                        { "uuid": "p-cmdr", "identifiers": { "tcgplayerProductId": "777" },
                          "contents": { "deck": [ { "name": "Some Commander Deck", "set": "xyz" } ] } },
                        { "uuid": "p-bundle", "identifiers": { "tcgplayerProductId": "778" },
                          "contents": { "card": [
                              { "uuid": "u-dungeon", "set": "xyz", "number": "20", "name": "Dungeon" }
                          ] } }
                    ]
                }
            }
        });
        serde_json::from_value(json).expect("token fixture parses")
    }

    fn rows_for<'r>(rows: &'r [RawMembership], tcg: &str) -> Vec<&'r RawMembership> {
        rows.iter()
            .filter(|r| r.tcgplayer_product_id == tcg)
            .collect()
    }

    /// A Secret Lair drop's token is one of the drop's cards: it resolves through the
    /// Secret Lair token bridge as a `contains` row, at the finish the deck states for it.
    #[test]
    fn secret_lair_drop_tokens_are_contains() {
        let rows = build_memberships(&token_fixture());
        assert!(has(&rows, "556834", "sf-card", "contains", false));
        assert!(has(&rows, "556834", "sf-wolf", "contains", false));
        assert!(!has(&rows, "556834", "sf-wolf", "contains", true));
        assert!(has(&rows, "556833", "sf-card", "contains", true));
        assert!(has(&rows, "556833", "sf-wolf", "contains", true));
        assert!(!has(&rows, "556833", "sf-wolf", "contains", false));
    }

    /// A Secret Lair **Commander deck** (type "Commander Deck", filed under `SLD`) keeps its
    /// numbered `SLD` token — the gate is the token printing, not the deck type — while the
    /// generic other-set token on the same board stays out.
    #[test]
    fn secret_lair_commander_deck_keeps_only_its_sld_tokens() {
        let rows = build_memberships(&token_fixture());
        assert!(has(&rows, "631564", "sf-sl-cmdr", "contains", false));
        assert!(has(&rows, "631564", "sf-shifter", "contains", true));
        assert!(!rows.iter().any(|r| r.scryfall_id == "sf-generic"));
        assert_eq!(rows_for(&rows, "631564").len(), 2);
    }

    /// An ordinary precon's tokens are accessories, never contents — a Commander precon
    /// keeps exactly the cards it had before the `tokens` board was read.
    #[test]
    fn non_secret_lair_deck_tokens_are_excluded() {
        let rows = build_memberships(&token_fixture());
        let cmdr = rows_for(&rows, "777");
        assert_eq!(cmdr.len(), 1, "{cmdr:?}");
        assert_eq!(cmdr[0].scryfall_id, "sf-cmdr");
    }

    /// A product naming a Secret Lair token directly in `contents.card` lists it (the Food
    /// token promo, whose only content it is), and under a `variable` config the row is
    /// `variable`. A direct ref to a generic token (a bundle's dungeon) still resolves to
    /// nothing, as a row or as a component link.
    #[test]
    fn direct_card_refs_resolve_only_secret_lair_tokens() {
        let all = token_fixture();
        let rows = build_memberships(&all);
        assert!(has(&rows, "710672", "sf-food", "contains", true));
        assert!(has(&rows, "704918", "sf-elf", "variable", true));
        assert!(
            !rows
                .iter()
                .any(|r| r.scryfall_id == "sf-elf" && r.membership != "variable")
        );
        assert!(rows_for(&rows, "778").is_empty());

        let idx = Indexes::build(&all);
        let card = |uuid: &str, set: &str, number: &str| ContentCard {
            uuid: Some(uuid.into()),
            set: Some(set.into()),
            number: Some(number.into()),
            foil: false,
            name: None,
        };
        // The composition builder's `child_card` link goes through the same `card_ref`.
        assert_eq!(idx.card_ref(&card("u-food", "sld", "918")), Some("sf-food"));
        assert_eq!(idx.card_ref(&card("u-dungeon", "xyz", "20")), None);
    }

    /// A drop deck inside a `variable` config yields its token as `variable`, and a deck
    /// filed under another set (`SLC`) resolves a token that lives in `SLD`'s `tokens[]`.
    #[test]
    fn drop_tokens_follow_variable_and_cross_set_lookups() {
        let rows = build_memberships(&token_fixture());
        assert!(has(&rows, "880", "sf-wolf", "variable", false));
        assert!(!has(&rows, "880", "sf-wolf", "contains", false));
        assert!(has(&rows, "990", "sf-wolf", "contains", false));
    }

    /// The token bridge is separate and subordinate: a token sharing a uuid or a
    /// `(set, number)` with a card never displaces the card in either card bridge, a token
    /// uuid never resolves where only a *card* uuid is expected (booster sheets, the precon
    /// builder), and only a Secret Lair token printing enters it at all — decided by the
    /// token's own `setCode`, not the set it is filed under.
    #[test]
    fn token_never_shadows_a_card_in_the_bridge() {
        let json = serde_json::json!({
            "data": {
                "SLD": {
                    "cards": [ { "uuid": "u-shared", "number": "1", "setCode": "SLD",
                                 "identifiers": { "scryfallId": "sf-card" } } ]
                },
                "ZZZ": {
                    "tokens": [
                        { "uuid": "u-shared", "number": "1", "setCode": "SLD",
                          "identifiers": { "scryfallId": "sf-token" } },
                        { "uuid": "u-only-token", "number": "2", "setCode": "SLD",
                          "identifiers": { "scryfallId": "sf-token-2" } },
                        { "uuid": "u-generic", "number": "3", "setCode": "ZZZ",
                          "identifiers": { "scryfallId": "sf-generic" } }
                    ]
                }
            }
        });
        let all: AllPrintings = serde_json::from_value(json).unwrap();
        let idx = Indexes::build(&all);
        assert_eq!(idx.scryfall_by_uuid("u-shared"), Some("sf-card"));
        assert_eq!(
            idx.scryfall_by_card_or_sl_token("u-shared"),
            Some("sf-card")
        );
        assert_eq!(
            idx.scryfall_by_card_or_sl_token("u-only-token"),
            Some("sf-token-2")
        );
        assert_eq!(idx.scryfall_by_card_or_sl_token("u-generic"), None);
        // Not reachable through the card-only bridges.
        assert_eq!(idx.scryfall_by_uuid("u-only-token"), None);
        let by_number = |number: &str| ContentCard {
            uuid: None,
            set: Some("sld".into()),
            number: Some(number.into()),
            foil: false,
            name: None,
        };
        assert_eq!(idx.card_ref(&by_number("1")), Some("sf-card"));
        assert_eq!(idx.card_ref(&by_number("2")), None);
    }

    /// `tokens` is a board like the others: absent and a stated `null` both read as empty
    /// (never failing the document), and a set-level `tokens: null` parses too.
    #[test]
    fn deck_and_set_tolerate_null_tokens() {
        let deck: Deck = serde_json::from_str(
            r#"{"name":"Null tokens","type":"Secret Lair Drop","tokens":null}"#,
        )
        .expect("a stated null tokens board must not fail the document");
        assert!(deck.tokens.is_empty());
        let absent: Deck = serde_json::from_str(r#"{"name":"No key"}"#).unwrap();
        assert!(absent.tokens.is_empty());
        let stated: Deck =
            serde_json::from_str(r#"{"tokens":[{"uuid":"u-1","count":1,"isFoil":true}]}"#).unwrap();
        assert_eq!(stated.tokens.len(), 1);
        assert!(stated.tokens[0].is_foil);
        let set: SetData = serde_json::from_str(r#"{"tokens":null}"#)
            .expect("a stated null set-level tokens list must not fail the document");
        assert!(set.tokens.is_empty());
    }

    /// Upstream states `"sealedProductUuids": null` on 933 decks (the first in `10E`, ~3 MB
    /// into the document), and a stated `null` is not covered by `#[serde(default)]`. Parsing
    /// is all-or-nothing over one shared fetch, so this one field failing took the precon
    /// build *and* the sealed-contents walk down with it. Pinned against the real shape.
    #[test]
    fn deck_tolerates_a_null_sealed_product_uuids() {
        let deck: Deck = serde_json::from_str(
            r#"{"code":"10E","commander":[],"mainBoard":[],"name":"Black Deck A",
                "releaseDate":"2008-05-02","sealedProductUuids":null,"sideBoard":[],
                "type":"Sample Deck"}"#,
        )
        .expect("a stated null must read as an empty list, not fail the document");
        assert!(deck.sealed_product_uuids.is_empty());
        // An absent key and a stated list still behave as before.
        let absent: Deck = serde_json::from_str(r#"{"name":"No key"}"#).unwrap();
        assert!(absent.sealed_product_uuids.is_empty());
        let stated: Deck =
            serde_json::from_str(r#"{"name":"Stated","sealedProductUuids":["a","b"]}"#).unwrap();
        assert_eq!(stated.sealed_product_uuids, vec!["a", "b"]);
    }

    /// The boards are never `null` upstream today, but the whole document is parsed
    /// all-or-nothing, so one of them turning null must degrade to a dropped deck (see
    /// [`null_as_empty_warned`]) rather than take the sealed sync down with it.
    #[test]
    fn deck_tolerates_null_boards() {
        let deck: Deck = serde_json::from_str(
            r#"{"name":"Null boards","mainBoard":null,"sideBoard":null,"commander":null}"#,
        )
        .expect("a stated null board must not fail the document");
        assert!(deck.main_board.is_empty());
        assert!(deck.side_board.is_empty());
        assert!(deck.commander.is_empty());
        // A stated board still reads normally.
        let stated: Deck =
            serde_json::from_str(r#"{"mainBoard":[{"uuid":"u-1","count":3}]}"#).unwrap();
        assert_eq!(stated.main_board.len(), 1);
        assert_eq!(stated.main_board[0].count, Some(3));
    }

    #[test]
    fn direct_card_resolves_by_set_and_number() {
        let rows = build_memberships(&fixture());
        // The bundle (1004) names its promo by (set, number) only — resolved via the map.
        assert!(has(&rows, "1004", "sf-promo", "contains", true));
    }

    #[test]
    fn variable_options_are_may_be_in() {
        let rows = build_memberships(&fixture());
        // The Secret-Lair-style product (1005) only *may* contain the promo.
        assert!(has(&rows, "1005", "sf-promo", "variable", true));
        // …and it is not asserted as a definite `contains`.
        assert!(!has(&rows, "1005", "sf-promo", "contains", true));
    }

    #[test]
    fn product_without_tcgplayer_id_is_skipped() {
        let rows = build_memberships(&fixture());
        // p-noid has contents but no tcgplayerProductId, so it contributes nothing: the
        // only product ids in the output are the five that carry a tcgplayerProductId.
        let products: HashSet<&str> = rows
            .iter()
            .map(|r| r.tcgplayer_product_id.as_str())
            .collect();
        assert_eq!(
            products,
            HashSet::from(["1001", "1002", "1003", "1004", "1005"]),
            "only products with a tcgplayerProductId appear"
        );
    }

    #[test]
    fn rows_are_deduplicated() {
        let rows = build_memberships(&fixture());
        let mut seen = HashSet::new();
        for r in &rows {
            assert!(seen.insert(r.clone()), "duplicate membership row: {r:?}");
        }
    }

    /// AllPrintings is a ~600 MB third-party document; a single object missing an
    /// expected field must never abort the whole parse. Every reference field is
    /// optional, and a card with no `uuid` still resolves by `(set, number)`, while a
    /// sealed/deck/pack reference missing its key is skipped rather than fatal.
    #[test]
    fn tolerates_missing_optional_fields() {
        let json = serde_json::json!({
            "data": { "SET": {
                // A card with NO uuid — resolvable only by (set, number).
                "cards": [
                    { "number": "5", "setCode": "SET", "identifiers": { "scryfallId": "sf-x" } }
                ],
                "sealedProduct": [
                    { "identifiers": { "tcgplayerProductId": "2001" },
                      "contents": {
                        "card": [ { "set": "set", "number": "5" } ],
                        // References missing their uuid / code — skipped, not fatal.
                        "sealed": [ { "name": "no uuid here" } ],
                        "deck": [ { "set": "set" } ],
                        "pack": [ { "set": "set" } ]
                      } }
                ]
            } }
        });
        let all: AllPrintings =
            serde_json::from_value(json).expect("parses despite missing fields");
        let rows = build_memberships(&all);
        // The uuid-less card still resolves by (set, number).
        assert!(rows.iter().any(|r| {
            r.tcgplayer_product_id == "2001"
                && r.scryfall_id == "sf-x"
                && r.membership == "contains"
        }));
        // The malformed sealed/deck/pack references contributed nothing but didn't panic.
        assert_eq!(rows.len(), 1);
    }

    // ---------- Composition (build_compositions) ----------

    fn find_component<'a>(
        rows: &'a [RawComponent],
        tcg: &str,
        kind: &str,
        name: &str,
    ) -> Option<&'a RawComponent> {
        rows.iter()
            .find(|c| c.tcgplayer_product_id == tcg && c.kind == kind && c.name == name)
    }

    /// A `sealed` component keeps its count and links to the sub-product it references
    /// (by uuid -> the child's tcgplayerProductId).
    #[test]
    fn sealed_component_links_to_child_product_with_count() {
        let comps = build_compositions(&fixture());
        // The box (1002) is "36× Draft Booster Pack", linked to the pack product (1001).
        let boxed = find_component(&comps, "1002", "sealed", "Draft Booster Pack")
            .expect("box lists its packs");
        assert_eq!(boxed.quantity, 36);
        assert_eq!(boxed.child_tcgplayer_product_id.as_deref(), Some("1001"));
    }

    /// Decks, promo cards, and physical extras all surface as line items; a promo card
    /// resolves to a Scryfall id link, the extras stay textual.
    #[test]
    fn deck_card_and_other_components_are_emitted() {
        let comps = build_compositions(&fixture());
        assert!(find_component(&comps, "1003", "deck", "Precon A").is_some());
        let promo =
            find_component(&comps, "1004", "card", "Foil Promo").expect("bundle lists its promo");
        assert_eq!(promo.child_scryfall_id.as_deref(), Some("sf-promo"));
        assert!(find_component(&comps, "1004", "other", "Spindown").is_some());
        assert!(find_component(&comps, "1004", "other", "Storage Box").is_some());
    }

    /// A bare booster pack (contents is a single `pack` sheet config) and a variable-only
    /// product contribute no composition — `pack` / `variable` are card-resolution only.
    #[test]
    fn pack_only_and_variable_products_have_no_composition() {
        let comps = build_compositions(&fixture());
        assert!(comps.iter().all(|c| c.tcgplayer_product_id != "1001"));
        assert!(comps.iter().all(|c| c.tcgplayer_product_id != "1005"));
    }

    /// Components are emitted in display order (kinds grouped: sealed → deck → card →
    /// other) — the bundle has no sealed/deck, so its promo card leads, then the extras.
    #[test]
    fn components_are_emitted_in_display_order() {
        let comps = build_compositions(&fixture());
        let bundle: Vec<&str> = comps
            .iter()
            .filter(|c| c.tcgplayer_product_id == "1004")
            .map(|c| c.kind)
            .collect();
        assert_eq!(bundle, vec!["card", "other", "other"]);
    }

    /// A card's God Pack traits read whatever shape upstream states them in: an odd one costs
    /// the card that trait, never the document.
    #[test]
    fn card_traits_tolerate_any_shape() {
        let read = |fields: &str| -> (CardRarity, bool, bool) {
            let card: CardEntry =
                serde_json::from_str(&format!("{{{fields}}}")).expect("the card parses");
            (card.rarity, card.booster_fun(), card.basic_land)
        };
        assert_eq!(
            read(r#""rarity":"mythic","supertypes":["Legendary"],"frameEffects":["legendary"]"#),
            (CardRarity::Mythic, false, false)
        );
        assert_eq!(
            read(r#""rarity":"rare","promoTypes":["surgefoil"],"supertypes":["Basic","Snow"]"#),
            (CardRarity::Rare, false, true)
        );
        let none = (CardRarity::Other, false, false);
        for fields in [
            "",
            r#""rarity":null,"promoTypes":null,"supertypes":null,"borderColor":null"#,
            r#""rarity":"special","promoTypes":[],"supertypes":[],"borderColor":"black""#,
            r#""rarity":3,"promoTypes":{"a":["b",{}]},"supertypes":true,"frameEffects":0"#,
            r#""rarity":["x"],"promoTypes":[1,null,{"k":"v"}],"supertypes":-1.5"#,
        ] {
            assert_eq!(read(fields), none, "{fields}");
        }
    }

    /// Any one treatment makes a printing Booster Fun — the promo type on its own, and the
    /// frame or border on a set whose cards don't carry it.
    #[test]
    fn booster_fun_is_read_off_the_treatment() {
        for fields in [
            r#""promoTypes":["universesbeyond","boosterfun"]"#,
            r#""promoTypes":["headliner","serialized"],"borderColor":"black""#,
            r#""frameEffects":["inverted","showcase"]"#,
            r#""frameEffects":["extendedart"],"borderColor":"black""#,
            r#""borderColor":"borderless""#,
        ] {
            let card: CardEntry = serde_json::from_str(&format!("{{{fields}}}")).expect("parses");
            assert!(card.booster_fun(), "{fields}");
        }
    }
}
