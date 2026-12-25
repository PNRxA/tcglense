//! The fabricated MTG catalog: vocabulary, set definitions, and the per-shape card
//! generators that build the same `ScryfallCard`/`ScryfallSet` values the real
//! importer consumes. Pure data — no DB access, no clock-derived identities.

use super::super::model::{CardFace, Prices, RelatedCard, ScryfallCard, ScryfallSet};

/// Colour the generated cards cycle through (Scryfall single-letter code, a display
/// word for the card name, and the mana symbol).
struct Color {
    code: &'static str,
    name: &'static str,
    mana: &'static str,
}

const COLORS: &[Color] = &[
    Color {
        code: "W",
        name: "White",
        mana: "{W}",
    },
    Color {
        code: "U",
        name: "Blue",
        mana: "{U}",
    },
    Color {
        code: "B",
        name: "Black",
        mana: "{B}",
    },
    Color {
        code: "R",
        name: "Red",
        mana: "{R}",
    },
    Color {
        code: "G",
        name: "Green",
        mana: "{G}",
    },
];

const RARITIES: &[&str] = &["common", "uncommon", "rare", "mythic"];
const NOUNS: &[&str] = &[
    "Sentinel",
    "Drake",
    "Golem",
    "Wraith",
    "Phoenix",
    "Elemental",
    "Knight",
    "Serpent",
    "Beast",
    "Sprite",
    "Warden",
    "Hydra",
];
const TYPES: &[&str] = &[
    "Creature — Construct",
    "Instant",
    "Sorcery",
    "Enchantment",
    "Artifact",
    "Creature — Spirit",
];
/// Rules text per [`TYPES`] slot (same cycle length, so a card's text suits its type): one
/// deckbuilding role each — a mana dork, a counterspell, a wrath, a draw engine, a mana rock,
/// and spot removal — so the deck-role read (issue #671) has something real to count over the
/// offline catalog and the e2e deck page shows bars rather than eight zeroes.
const ORACLE_TEXTS: &[&str] = &[
    "{T}: Add {C}.",
    "Counter target spell.",
    "Destroy all creatures. They can't be regenerated.",
    "At the beginning of your upkeep, draw a card.",
    "{T}: Add {C}{C}.",
    "When this creature enters, exile target creature an opponent controls.",
];

/// The illustrators the seed credits (display credit + Scryfall-style artist ids), picked
/// deterministically per card, so the card page's artist link (issue #673) filters the
/// catalog to a *subset* rather than returning everything. The last is a co-credit — one
/// display string, two ids, exactly as Scryfall ships a two-artist card — so the artist
/// statistics' credit split has something to split offline.
pub(super) const ARTISTS: &[(&str, &[&str])] = &[
    ("Dummy Ashgrove", &["dummy-artist-0001"]),
    ("Dummy Corvid", &["dummy-artist-0002"]),
    ("Dummy Brightwater", &["dummy-artist-0003"]),
    (
        "Dummy Ashgrove & Dummy Corvid",
        &["dummy-artist-0001", "dummy-artist-0002"],
    ),
];

/// Guest illustrators, one credit per printing of the [`GUEST_ARTIST_SETS`] (in seed order,
/// the reprinted relic aside — [`credit_guest_artists`]), so the artist leaderboard has more
/// artists than its first page (the SPA shows 20, then "Show more") without seeding more
/// cards. The base set keeps the three [`ARTISTS`], so the set statistics' artist count and
/// the art-tag seed's per-artist subjects stand. On purpose, among them:
/// - **a co-credit** (`"Dummy Moss & Dummy Fenwick"`, two ids) whose artists also paint solo;
/// - **one artist whose name holds ` & `** (`"Dummy Rook & Wren"`, one id — kept whole, like
///   `"Greg & Tim Hildebrandt"`);
/// - **a name inside another** (`"Dummy Lee"` in `"Dummy Leeward"`), on different cards, so
///   an artist link has to be exact to tell them apart.
///
/// Four artists paint two printings and the rest one, so the leaderboard's order is decided
/// by the counts first and the name after.
pub(super) const GUEST_ARTISTS: &[(&str, &[&str])] = &[
    ("Dummy Leeward", &["dummy-artist-0101"]),
    ("Dummy Lee", &["dummy-artist-0102"]),
    (
        "Dummy Moss & Dummy Fenwick",
        &["dummy-artist-0103", "dummy-artist-0104"],
    ),
    ("Dummy Moss", &["dummy-artist-0103"]),
    ("Dummy Fenwick", &["dummy-artist-0104"]),
    ("Dummy Rook & Wren", &["dummy-artist-0105"]),
    ("Dummy Leeward", &["dummy-artist-0101"]),
    ("Dummy Rook & Wren", &["dummy-artist-0105"]),
    ("Dummy Alder", &["dummy-artist-0106"]),
    ("Dummy Birchwood", &["dummy-artist-0107"]),
    ("Dummy Cinder", &["dummy-artist-0108"]),
    ("Dummy Dunmore", &["dummy-artist-0109"]),
    ("Dummy Ember", &["dummy-artist-0110"]),
    ("Dummy Fallow", &["dummy-artist-0111"]),
    ("Dummy Gale", &["dummy-artist-0112"]),
    ("Dummy Harrow", &["dummy-artist-0113"]),
    ("Dummy Inkwell", &["dummy-artist-0114"]),
    ("Dummy Juniper", &["dummy-artist-0115"]),
    ("Dummy Kestrel", &["dummy-artist-0116"]),
    ("Dummy Larkspur", &["dummy-artist-0117"]),
    ("Dummy Marlow", &["dummy-artist-0118"]),
    ("Dummy Nettle", &["dummy-artist-0119"]),
    ("Dummy Oriel", &["dummy-artist-0120"]),
    ("Dummy Pike", &["dummy-artist-0121"]),
];

/// The sets whose printings carry the [`GUEST_ARTISTS`]: the Universe set's numbered cards,
/// the Secret Lair stand-in and the Zeta Set — 24 printings, one credit each.
const GUEST_ARTIST_SETS: [&str; 3] = ["dmu", "sld", "slz"];

/// Credit the [`GUEST_ARTIST_SETS`]' printings to the [`GUEST_ARTISTS`], in seed order. The
/// reprinted relic keeps its one painter (Corvid's most-printed artwork).
fn credit_guest_artists(cards: &mut [ScryfallCard]) {
    let guests = cards.iter_mut().filter(|c| {
        GUEST_ARTIST_SETS.contains(&c.set.as_str())
            && c.oracle_id.as_deref() != Some(REPRINT_ORACLE_ID)
    });
    for (card, (artist, ids)) in guests.zip(GUEST_ARTISTS) {
        card.artist = Some(artist.to_string());
        card.artist_ids = Some(ids.iter().map(|id| id.to_string()).collect());
    }
}

/// Static definition of a seeded set; `card_count` is derived from [`dummy_cards`].
struct SetDef {
    code: &'static str,
    name: &'static str,
    set_type: &'static str,
    released: &'static str,
    parent: Option<&'static str>,
}

const BASE_SET: SetDef = SetDef {
    code: "dmb",
    name: "Dummy Base Set",
    set_type: "expansion",
    released: "2024-01-15",
    parent: None,
};
const UNIVERSE_SET: SetDef = SetDef {
    code: "dmu",
    name: "Dummy Universe",
    set_type: "expansion",
    released: "2024-06-20",
    parent: None,
};
const TOKEN_SET: SetDef = SetDef {
    code: "tdmb",
    name: "Dummy Base Set Tokens",
    set_type: "token",
    released: "2024-01-15",
    parent: Some("dmb"),
};
/// Secret Lair Drop stand-in: pinned to the top of both the card and sealed catalog
/// landings' "Featured" sections regardless of its (early) release date, so a seeded
/// catalog exercises that pinning offline. Its sealed products live in
/// [`super::products::dummy_products`].
const SECRET_LAIR_SET: SetDef = SetDef {
    code: "sld",
    name: "Dummy Secret Lair Drop",
    // Matches Scryfall's real `sld` set_type; a continuously-restocked line, not a dated set.
    set_type: "box",
    released: "2019-12-02",
    parent: None,
};

/// The Zeta Set stand-in (`slz`): a Secret Lair release Scryfall files as its own top-level
/// `box` set, whose gallery groups the cards into three print-treatment sections the card data
/// doesn't distinguish (every printing is black-bordered, full-art, nonfoil). The seed gives it
/// two cards per section, at collector numbers the committed `sld_drops.json` lists under each
/// ([`ZETA_SECTION_NUMBERS`]), so the offline catalog exercises a *second* drop-grouped set.
const ZETA_SET: SetDef = SetDef {
    code: "slz",
    name: "Dummy Zeta Set",
    set_type: "box",
    released: "2026-09-02",
    parent: None,
};

/// An old expansion and a recent masters set for the reprint statistics
/// (`handlers::catalog::reprints`): a card reprinted across both, one reprinted only long ago,
/// one never reprinted, and two basic lands printed in each — see [`reprint_watch_cards`].
const ORIGINS_SET: SetDef = SetDef {
    code: "dmo",
    name: "Dummy Origins",
    set_type: "expansion",
    released: "2003-10-03",
    parent: None,
};
const REMASTERED_SET: SetDef = SetDef {
    code: "dmr",
    name: "Dummy Remastered",
    set_type: "masters",
    released: "2025-11-14",
    parent: None,
};

/// Collector numbers of the dummy Zeta Set cards: two in each of Scryfall's sections —
/// Photocopy Cards (1–121), Photocopy Negatives (122–242), Color Banding Cards (243–363).
/// The commander set (the commander landscape's offline seed): a handful of cards that can
/// lead a Commander deck across several colour identities and printing years — each printing
/// dated on its own, like the Secret Lair drops — plus one legendary land that can't, so
/// `/stats/:game/commander` reads as a landscape rather than a single white pair.
const COMMANDER_SET: SetDef = SetDef {
    code: "dla",
    name: "Dummy Legends Anthology",
    set_type: "commander",
    released: "2025-03-14",
    parent: None,
};

const ZETA_SECTION_NUMBERS: [i32; 6] = [1, 2, 122, 123, 243, 244];

/// Per-drop release dates for the dummy Secret Lair cards. Collector numbers 1-5 group into the
/// "Eldraine Wonderland" drop (given a future date, so the by-drop view shows a "Releases …" due
/// date offline) and 6 into "Restless in Peace" (already released). Distinct so the two drops
/// demonstrate both states; the by-drop response derives each drop's date from its cards.
const SECRET_LAIR_UPCOMING_RELEASE: &str = "2026-09-25";
const SECRET_LAIR_PAST_RELEASE: &str = "2024-10-04";

/// Number of plain numbered cards in the base set. Kept above `DEFAULT_PAGE_SIZE`
/// (60) so the set view exercises pagination / `has_more`.
pub(super) const BASE_NUMBERED: i32 = 75;

/// Stable per-card external id, e.g. `dummy-dmb-0007`. Embeds the set code so ids are
/// unique across sets and fixed across reboots (the upsert conflict key).
fn card_id(set_code: &str, n: i32) -> String {
    format!("dummy-{set_code}-{n:04}")
}

/// Deterministic, well-formed decimal price strings. The API stores and returns these
/// verbatim (`Option<String>`), so they only need to look like prices.
fn dummy_prices(n: i32) -> Prices {
    let base = f64::from(n);
    Prices {
        usd: Some(format!("{:.2}", base * 0.25)),
        usd_foil: Some(format!("{:.2}", base * 0.75)),
        usd_etched: None,
        eur: Some(format!("{:.2}", base * 0.20)),
        tix: Some(format!("{:.2}", base * 0.03)),
    }
}

/// Deterministic per-format legalities mirroring the real column's shape (all format
/// keys present, values `legal`/`not_legal`/`banned`/`restricted`), so the legality
/// panel and deck breach checks (issue #557) are exercisable offline. Tokens are
/// `not_legal` everywhere (as on Scryfall); otherwise the interesting statuses land on
/// a deterministic spread of cards: some banned in modern/legacy/commander, some
/// restricted in vintage, pauper tracks rarity, and rotating formats skip some cards.
fn dummy_legalities(rarity: &str, type_line: Option<&str>, seed: usize) -> serde_json::Value {
    if type_line.is_some_and(|t| t.contains("Token")) {
        let all: serde_json::Map<String, serde_json::Value> = LEGALITY_FORMATS
            .iter()
            .map(|f| ((*f).to_string(), "not_legal".into()))
            .collect();
        return serde_json::Value::Object(all);
    }
    let standard = if seed % 3 == 0 { "legal" } else { "not_legal" };
    // Half the Standard cards leave at the next rotation (`catalog::rotation`).
    let future = if seed % 6 == 0 { "legal" } else { "not_legal" };
    let modern = if seed % 7 == 0 { "banned" } else { "legal" };
    let vintage = if seed % 9 == 0 { "restricted" } else { "legal" };
    let legacy = if seed % 13 == 0 { "banned" } else { "legal" };
    let commander = if seed % 17 == 0 { "banned" } else { "legal" };
    let pauper = if rarity == "common" {
        "legal"
    } else {
        "not_legal"
    };
    serde_json::json!({
        "standard": standard,
        "future": future,
        "alchemy": standard,
        "standardbrawl": standard,
        "pioneer": if seed % 5 == 0 { "not_legal" } else { "legal" },
        "modern": modern,
        "legacy": legacy,
        "vintage": vintage,
        "pauper": pauper,
        "paupercommander": pauper,
        "commander": commander,
        "oathbreaker": commander,
        "duel": commander,
        "predh": commander,
        "brawl": "legal",
        "competitivebrawl": "legal",
        "historic": "legal",
        "timeless": "legal",
        "gladiator": "legal",
        "penny": if seed % 2 == 0 { "legal" } else { "not_legal" },
        "oldschool": "not_legal",
        "premodern": if seed % 4 == 0 { "legal" } else { "not_legal" },
        "tlr": "legal",
    })
}

/// Every format key the dummy legalities object carries (the real Scryfall key set).
const LEGALITY_FORMATS: &[&str] = &[
    "standard",
    "future",
    "alchemy",
    "standardbrawl",
    "pioneer",
    "modern",
    "legacy",
    "vintage",
    "pauper",
    "paupercommander",
    "commander",
    "oathbreaker",
    "duel",
    "predh",
    "brawl",
    "competitivebrawl",
    "historic",
    "timeless",
    "gladiator",
    "penny",
    "oldschool",
    "premodern",
    "tlr",
];

/// The fields that vary per generated card; the constant ones (paper, English,
/// non-digital, no images) are filled in by [`SeedCard::into_scryfall`].
struct SeedCard {
    external_id: String,
    /// Gameplay identity shared across a card's printings. `None` for cards with a
    /// single printing; reprints share one id so the "other printings" list groups them.
    oracle_id: Option<String>,
    name: String,
    set_code: &'static str,
    set_name: &'static str,
    released: &'static str,
    collector_number: String,
    rarity: &'static str,
    layout: &'static str,
    mana_cost: Option<String>,
    cmc: Option<f64>,
    type_line: Option<String>,
    /// Rules text; `None` for the special cards, whose point is a printing quirk.
    oracle_text: Option<String>,
    colors: Vec<String>,
    prices: Prices,
    card_faces: Option<Vec<CardFace>>,
}

impl SeedCard {
    fn into_scryfall(self) -> ScryfallCard {
        let colors = if self.colors.is_empty() {
            None
        } else {
            Some(self.colors)
        };
        // Seeded off the external id's bytes: stable across runs (the determinism test
        // relies on it) yet varied enough to hit every legality status somewhere.
        let legality_seed: usize = self.external_id.bytes().map(usize::from).sum();
        let legalities = dummy_legalities(self.rarity, self.type_line.as_deref(), legality_seed);
        // Print details (issue #673): every printing names an illustrator, the finishes it
        // was printed in and its frame, so the card page's print-details block always has
        // something to render offline. Seeded off the same stable byte sum as the
        // legalities, so the artist split is deterministic run to run.
        let (artist, artist_ids) = ARTISTS[legality_seed % ARTISTS.len()];
        let id_hash = external_id_hash(&self.external_id);
        ScryfallCard {
            id: self.external_id,
            oracle_id: self.oracle_id,
            name: self.name,
            lang: "en".to_string(),
            released_at: Some(self.released.to_string()),
            set: self.set_code.to_string(),
            set_name: self.set_name.to_string(),
            collector_number: self.collector_number,
            rarity: Some(self.rarity.to_string()),
            layout: Some(self.layout.to_string()),
            mana_cost: self.mana_cost,
            cmc: self.cmc,
            type_line: self.type_line,
            oracle_text: self.oracle_text,
            power: None,
            toughness: None,
            loyalty: None,
            color_identity: colors.clone(),
            colors,
            digital: Some(false),
            // Paper-only and no images keeps the catalog fully offline.
            games: vec!["paper".to_string()],
            image_uris: None,
            card_faces: self.card_faces,
            prices: Some(self.prices),
            legalities: Some(legalities),
            artist: Some(artist.to_string()),
            artist_ids: Some(artist_ids.iter().map(|id| id.to_string()).collect()),
            // Both finishes by default; the handful of exceptions (a nonfoil-only promo, a
            // foil-only card, an etched reprint) are stamped in [`dummy_cards`].
            finishes: Some(vec!["nonfoil".to_string(), "foil".to_string()]),
            frame: Some("2015".to_string()),
            // External ids (issue #686), hashed off the external id so they're stable run
            // to run and (near-)unique across the catalog: every printing carries a
            // TCGplayer + Cardmarket id, while the Gatherer / Magic Online / Arena ids
            // land on a subset, so the card page and the exports see both states offline.
            tcgplayer_id: Some(500_000 + id_hash),
            cardmarket_id: Some(700_000 + id_hash),
            multiverse_ids: (id_hash % 3 != 0).then(|| vec![400_000 + id_hash]),
            mtgo_id: (id_hash % 2 == 0).then_some(80_000 + id_hash),
            mtgo_foil_id: (id_hash % 2 == 0).then_some(80_001 + id_hash),
            arena_id: (id_hash % 4 == 0).then_some(60_000 + id_hash),
            // A first printing unless [`dummy_cards`] stamps it a reprint (the catalog
            // almanac's new-vs-reprint split reads the flag).
            reprint: Some(false),
            // Parity fields the dummy catalog doesn't fabricate default to None/absent.
            ..Default::default()
        }
    }
}

/// A stable, well-spread integer off a card's external id (FNV-1a), for the fabricated
/// external ids: a byte *sum* (the legality seed) collides between cards far too often to
/// stand in for a product id. The range is wide (nine million) so the seed test's
/// uniqueness assertion holds by construction rather than by luck as the catalog grows —
/// the ids are synthetic, so a wide number costs nothing.
fn external_id_hash(external_id: &str) -> i32 {
    let mut hash: u32 = 0x811c_9dc5;
    for byte in external_id.bytes() {
        hash ^= u32::from(byte);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    (hash % 9_000_000) as i32
}

/// A standard numbered card; its attributes cycle deterministically by number.
fn numbered_card(set: &SetDef, n: i32) -> ScryfallCard {
    let idx = (n - 1) as usize;
    let color = &COLORS[idx % COLORS.len()];
    let rarity = RARITIES[idx % RARITIES.len()];
    let noun = NOUNS[idx % NOUNS.len()];
    let type_line = TYPES[idx % TYPES.len()];
    let oracle_text = ORACLE_TEXTS[idx % ORACLE_TEXTS.len()];
    let generic = (idx % 4) as i64 + 1;
    let mut card = SeedCard {
        external_id: card_id(set.code, n),
        oracle_id: None,
        name: format!("Dummy {} {}", color.name, noun),
        oracle_text: Some(oracle_text.to_string()),
        set_code: set.code,
        set_name: set.name,
        released: set.released,
        collector_number: n.to_string(),
        rarity,
        layout: "normal",
        mana_cost: Some(format!("{{{generic}}}{symbol}", symbol = color.mana)),
        cmc: Some(generic as f64 + 1.0),
        type_line: Some(type_line.to_string()),
        colors: vec![color.code.to_string()],
        prices: dummy_prices(n),
        card_faces: None,
    }
    .into_scryfall();
    // The creatures get a printed power/toughness and a keyword or two (the catalog almanac's
    // creature-size and keyword figures, and the card page's P/T row). One Spirit in twelve
    // has a `*` power, like a real characteristic-defining creature, which the almanac skips.
    if type_line.starts_with("Creature") {
        let power = if idx % 12 == 11 {
            "*".to_string()
        } else {
            (generic + (idx % 3) as i64).to_string()
        };
        card.power = Some(power);
        card.toughness = Some((generic + 1).to_string());
        card.keywords = Some(
            CREATURE_KEYWORDS[idx % CREATURE_KEYWORDS.len()]
                .iter()
                .map(|k| (*k).to_string())
                .collect(),
        );
    }
    card
}

/// The keyword abilities the seeded creatures cycle through. Deliberately not `Flying`,
/// `Trample` or `Haste`: the `kw:` search tests insert their own cards with those and expect
/// to be the only matches.
const CREATURE_KEYWORDS: &[&[&str]] = &[
    &["Vigilance"],
    &["Deathtouch"],
    &["Menace", "Reach"],
    &["Lifelink", "Vigilance"],
    &["Defender"],
];

/// A double-faced (transform) card, exercising the `card_faces` JSON path. No face
/// carries an image, so it stays offline and `has_image` is false.
fn transform_card(set: &SetDef, n: i32) -> ScryfallCard {
    SeedCard {
        external_id: card_id(set.code, n),
        oracle_id: None,
        name: "Dummy Daybound Werewolf // Dummy Nightbound Wolf".to_string(),
        set_code: set.code,
        set_name: set.name,
        released: set.released,
        collector_number: n.to_string(),
        rarity: "rare",
        layout: "transform",
        // Transform cards carry per-face costs, not a top-level mana cost.
        mana_cost: None,
        cmc: Some(3.0),
        type_line: Some("Creature — Human Werewolf // Creature — Werewolf".to_string()),
        oracle_text: None,
        colors: vec!["G".to_string()],
        prices: dummy_prices(n),
        card_faces: Some(vec![
            CardFace {
                name: Some("Dummy Daybound Werewolf".to_string()),
                mana_cost: Some("{2}{G}".to_string()),
                type_line: Some("Creature — Human Werewolf".to_string()),
                oracle_text: None,
                power: None,
                toughness: None,
                loyalty: None,
                image_uris: None,
                // Flavour text on *both* faces: the ingest joins them with `\n//\n` (like
                // oracle text), so the seed exercises the multi-faced flavour column the
                // card page renders (issue #673).
                flavor_text: Some("By day it counts the hours.".to_string()),
                ..Default::default()
            },
            CardFace {
                name: Some("Dummy Nightbound Wolf".to_string()),
                mana_cost: Some(String::new()),
                type_line: Some("Creature — Werewolf".to_string()),
                oracle_text: None,
                power: None,
                toughness: None,
                loyalty: None,
                image_uris: None,
                flavor_text: Some("By night it counts nothing at all.".to_string()),
                ..Default::default()
            },
        ]),
    }
    .into_scryfall()
}

/// A card whose collector number has no leading digit, so `collector_number_int` is
/// NULL — exercises the NULLS-LAST ordering in `list_set_cards`.
fn special_card(set: &SetDef, n: i32, collector_number: &str, name: &str) -> ScryfallCard {
    let mut card = SeedCard {
        external_id: card_id(set.code, n),
        oracle_id: None,
        name: name.to_string(),
        set_code: set.code,
        set_name: set.name,
        released: set.released,
        collector_number: collector_number.to_string(),
        rarity: "mythic",
        layout: "normal",
        mana_cost: Some("{3}{W}".to_string()),
        cmc: Some(4.0),
        type_line: Some("Legendary Creature — Avatar".to_string()),
        oracle_text: None,
        colors: vec!["W".to_string()],
        prices: dummy_prices(n),
        card_faces: None,
    }
    .into_scryfall();
    // A borderless promo printing, so the offline base set has a second treatment for the
    // by-treatment view (issue #282) alongside the showcase card above.
    card.border_color = Some("borderless".to_string());
    card
}

/// A foil-only printing: no regular `usd` price, only a `usd_foil` one. Some real
/// cards are sold only as foils, so the browse views surface (and price-sort on)
/// the foil price as a fallback — this card exercises that path offline.
fn foil_only_card(set: &SetDef, n: i32) -> ScryfallCard {
    let mut card = SeedCard {
        external_id: card_id(set.code, n),
        oracle_id: None,
        name: "Dummy Foil-Only Showcase".to_string(),
        set_code: set.code,
        set_name: set.name,
        released: set.released,
        collector_number: n.to_string(),
        rarity: "rare",
        layout: "normal",
        mana_cost: Some("{2}{R}".to_string()),
        cmc: Some(3.0),
        type_line: Some("Creature — Dragon".to_string()),
        oracle_text: None,
        colors: vec!["R".to_string()],
        prices: Prices {
            usd: None,
            usd_foil: Some("19.99".to_string()),
            usd_etched: None,
            eur: None,
            tix: None,
        },
        card_faces: None,
    }
    .into_scryfall();
    // A "Showcase" printing carries the showcase frame effect, so an offline seed exercises
    // the by-treatment view (issue #282): the base set groups into Normal + Showcase +
    // Borderless (the promo below).
    card.frame_effects = Some(vec!["showcase".to_string()]);
    // Sold only as a foil, so its finish list says so too (issue #673): one seeded card
    // whose finishes are not the default nonfoil+foil pair.
    card.finishes = Some(vec!["foil".to_string()]);
    card
}

/// A Battle — the one card type with a printed **defense** box (issue #673), and the only
/// shape of card whose detail page has a defense row to render.
///
/// Modelled the way Scryfall models a real Siege: a two-faced object whose **front** face
/// carries the defense (the ingest folds that face value up into the top-level `defense`
/// column the card page reads), with the back face the creature it flips into.
fn battle_card(set: &SetDef, n: i32) -> ScryfallCard {
    SeedCard {
        external_id: card_id(set.code, n),
        oracle_id: None,
        name: "Dummy Siege // Dummy Aftermath".to_string(),
        set_code: set.code,
        set_name: set.name,
        released: set.released,
        collector_number: n.to_string(),
        rarity: "rare",
        layout: "battle",
        // Like a transform card, the cost is per-face.
        mana_cost: None,
        cmc: Some(4.0),
        type_line: Some("Battle — Siege // Creature — Angel".to_string()),
        oracle_text: None,
        colors: vec!["W".to_string()],
        prices: dummy_prices(n),
        card_faces: Some(vec![
            CardFace {
                name: Some("Dummy Siege".to_string()),
                mana_cost: Some("{3}{W}".to_string()),
                type_line: Some("Battle — Siege".to_string()),
                defense: Some("5".to_string()),
                ..Default::default()
            },
            CardFace {
                name: Some("Dummy Aftermath".to_string()),
                mana_cost: Some(String::new()),
                type_line: Some("Creature — Angel".to_string()),
                ..Default::default()
            },
        ]),
    }
    .into_scryfall()
}

/// A token printing (no mana cost, no market price) for the token child set.
///
/// It carries an `oracle_id` like a real token does: that shared gameplay identity is what
/// groups a token's per-set printings into one entry on the deck page's token panel, so a
/// seeded catalog has to have it for the offline suite to exercise that path at all.
fn token_card(set: &SetDef, n: i32) -> ScryfallCard {
    let idx = (n - 1) as usize;
    let color = &COLORS[idx % COLORS.len()];
    let noun = NOUNS[idx % NOUNS.len()];
    SeedCard {
        external_id: card_id(set.code, n),
        oracle_id: Some(format!("dummy-oracle-token-{n:04}")),
        name: format!("Dummy {} {} Token", color.name, noun),
        set_code: set.code,
        set_name: set.name,
        released: set.released,
        collector_number: n.to_string(),
        rarity: "common",
        layout: "token",
        mana_cost: None,
        cmc: Some(0.0),
        type_line: Some(format!("Token Creature — {noun}")),
        oracle_text: None,
        colors: vec![color.code.to_string()],
        prices: Prices {
            usd: None,
            usd_foil: None,
            usd_etched: None,
            eur: None,
            tix: None,
        },
        card_faces: None,
    }
    .into_scryfall()
}

/// Shared gameplay identity for the reprinted card, so its printings group as one
/// (mirrors a real Scryfall `oracle_id`; only needs to be stable and distinct). Also the
/// oracle id the dummy rulings hang off (see `super::seed_rulings`), so both printings of
/// the reprinted card show the same "Notes and Rules Information" offline.
pub(super) const REPRINT_ORACLE_ID: &str = "dummy-oracle-reprint-0001";

/// The gameplay identities the seed gives base cards #1–#6 (see [`dummy_cards`]), in
/// order — the ids the dummy combos and the oracle-tag seed (`seed_oracle_tags`) hang off.
pub(super) const BASE_ORACLE_IDS: [&str; 6] = [
    "dummy-oracle-base-0001",
    "dummy-oracle-base-0002",
    "dummy-oracle-base-0003",
    "dummy-oracle-base-0004",
    "dummy-oracle-base-0005",
    "dummy-oracle-base-0006",
];

/// Artwork identities for the art-tag seed (`seed_art_tags`): the reprint pair shares
/// one illustration (a reprint reuses the painting, which is exactly what art tags key
/// on), and base #1 carries its own.
pub(super) const REPRINT_ILLUSTRATION_ID: &str = "dummy-illustration-relic-0001";
pub(super) const BASE_ONE_ILLUSTRATION_ID: &str = "dummy-illustration-base-0001";

/// One printing of a card reprinted across sets: every printing shares the same
/// name and `oracle_id` but lives in its own set with its own collector number and
/// price. Seeding two of these gives the card-detail "other printings" list (issue
/// #63) something to show offline.
fn reprint_card(set: &SetDef, n: i32) -> ScryfallCard {
    let mut card = SeedCard {
        external_id: card_id(set.code, n),
        oracle_id: Some(REPRINT_ORACLE_ID.to_string()),
        name: "Dummy Reprinted Relic".to_string(),
        set_code: set.code,
        set_name: set.name,
        released: set.released,
        collector_number: n.to_string(),
        rarity: "rare",
        layout: "normal",
        mana_cost: Some("{2}".to_string()),
        cmc: Some(2.0),
        type_line: Some("Artifact".to_string()),
        oracle_text: None,
        colors: vec![],
        prices: dummy_prices(n),
        card_faces: None,
    }
    .into_scryfall();
    // Both printings reuse the same painting, so the art-tag seed can prove `art:`
    // matches by artwork (illustration), not by printing.
    card.illustration_id = Some(REPRINT_ILLUSTRATION_ID.to_string());
    // One painting, one painter: both printings credit the same artist (the per-card pick
    // would split them), so the artist statistics' "most-printed artwork" counts both.
    card.artist = Some(ARTISTS[1].0.to_string());
    card.artist_ids = Some(ARTISTS[1].1.iter().map(|id| id.to_string()).collect());
    // A mana rock: the seed has no land, so this artifact is what carries `produced_mana`
    // for the card page's "produces" row (issue #673).
    card.produced_mana = Some(vec!["C".to_string()]);
    card.flavor_text = Some("Every age digs it up and calls it new.".to_string());
    card
}

/// One printing for [`reprint_watch_cards`]: a fixed oracle id, name, type and USD price.
#[allow(clippy::too_many_arguments)]
fn watch_printing(
    set: &SetDef,
    n: i32,
    oracle: &str,
    name: &str,
    rarity: &'static str,
    type_line: &str,
    usd: &str,
    usd_foil: Option<&str>,
) -> ScryfallCard {
    SeedCard {
        external_id: card_id(set.code, n),
        oracle_id: Some(oracle.to_string()),
        name: name.to_string(),
        set_code: set.code,
        set_name: set.name,
        released: set.released,
        collector_number: n.to_string(),
        rarity,
        layout: "normal",
        mana_cost: None,
        cmc: Some(0.0),
        type_line: Some(type_line.to_string()),
        oracle_text: None,
        colors: vec![],
        prices: Prices {
            usd: Some(usd.to_string()),
            usd_foil: usd_foil.map(str::to_string),
            usd_etched: None,
            eur: None,
            tix: None,
        },
        card_faces: None,
    }
    .into_scryfall()
}

/// The reprint statistics' offline cases (`handlers::catalog::reprints`), in their own two
/// sets so no other seeded set's contents move: an idol printed three times across both (the
/// most-reprinted list and the widest price gap), a tome reprinted only within the old set
/// (due for a reprint), a monolith printed once (never reprinted), and Plains and Island in
/// each set (the basic lands, ranked apart).
fn reprint_watch_cards() -> Vec<ScryfallCard> {
    const IDOL: &str = "dummy-oracle-idol-0001";
    const TOME: &str = "dummy-oracle-tome-0001";
    const PLAINS: &str = "dummy-oracle-plains-0001";
    const ISLAND: &str = "dummy-oracle-island-0001";
    let idol = "Dummy Timeworn Idol";
    let tome = "Dummy Forgotten Tome";
    let mut cards = vec![
        watch_printing(
            &ORIGINS_SET,
            1,
            IDOL,
            idol,
            "rare",
            "Artifact",
            "18.00",
            Some("40.00"),
        ),
        watch_printing(&ORIGINS_SET, 2, TOME, tome, "rare", "Sorcery", "9.00", None),
        watch_printing(
            &ORIGINS_SET,
            3,
            TOME,
            tome,
            "rare",
            "Sorcery",
            "11.00",
            None,
        ),
        watch_printing(
            &ORIGINS_SET,
            4,
            "dummy-oracle-monolith-0001",
            "Dummy Lone Monolith",
            "mythic",
            "Artifact",
            "95.00",
            None,
        ),
        watch_printing(
            &ORIGINS_SET,
            5,
            PLAINS,
            "Plains",
            "common",
            "Basic Land — Plains",
            "0.15",
            None,
        ),
        watch_printing(
            &ORIGINS_SET,
            6,
            ISLAND,
            "Island",
            "common",
            "Basic Land — Island",
            "0.15",
            None,
        ),
        watch_printing(
            &REMASTERED_SET,
            1,
            IDOL,
            idol,
            "rare",
            "Artifact",
            "6.50",
            Some("12.00"),
        ),
        watch_printing(
            &REMASTERED_SET,
            2,
            PLAINS,
            "Plains",
            "common",
            "Basic Land — Plains",
            "0.10",
            None,
        ),
        watch_printing(
            &REMASTERED_SET,
            3,
            ISLAND,
            "Island",
            "common",
            "Basic Land — Island",
            "0.10",
            None,
        ),
        watch_printing(
            &REMASTERED_SET,
            4,
            IDOL,
            idol,
            "mythic",
            "Artifact",
            "22.00",
            None,
        ),
    ];
    // Oldest set first, so every printing after a card's first is stamped a reprint (the
    // catalog almanac's new-vs-reprint split reads the flag).
    let mut seen = std::collections::HashSet::new();
    for card in &mut cards {
        if !seen.insert(card.oracle_id.clone()) {
            card.reprint = Some(true);
        }
    }
    cards
}

/// Token printings in the token child set.
const DUMMY_TOKENS: i32 = 5;

/// A card the seed gives an *extra* token, so a multi-token maker exists offline.
const TWO_TOKEN_CARD: i32 = 6;
/// A card the seed gives an emblem whose own printing is deliberately **not** in the
/// catalog, so the "referenced printing we don't hold" path — name and type line, no
/// artwork — is exercised offline too.
const EMBLEM_CARD: i32 = 9;

/// Relate a deterministic slice of the seeded expansions to the seeded tokens, the way
/// Scryfall's `all_parts` relates a real card to the tokens it makes.
///
/// Every third card makes one token, so a deck of them shares makers across a handful of
/// tokens (which is what the panel is for); one card makes two, and one names an emblem that
/// resolves to nothing. Deterministic, like every other generator here — the seed is
/// compared run to run by `generators_are_deterministic`.
fn attach_token_parts(cards: &mut [ScryfallCard]) {
    // The token printings' own names/type lines ride the relation, exactly as upstream: a
    // reference is readable even when the printing behind it isn't in the catalog.
    let tokens: Vec<RelatedCard> = cards
        .iter()
        .filter(|c| c.set == TOKEN_SET.code)
        .map(|c| RelatedCard {
            id: c.id.clone(),
            component: Some("token".to_string()),
            name: Some(c.name.clone()),
            type_line: c.type_line.clone(),
        })
        .collect();
    if tokens.is_empty() {
        return;
    }

    for card in cards.iter_mut() {
        if card.set != BASE_SET.code && card.set != UNIVERSE_SET.code {
            continue;
        }
        let Ok(n) = card.collector_number.parse::<i32>() else {
            continue;
        };
        let mut parts: Vec<RelatedCard> = Vec::new();
        if n % 3 == 0 {
            let token = &tokens[((n / 3) as usize) % tokens.len()];
            parts.push(clone_part(token));
        }
        if n == TWO_TOKEN_CARD {
            parts.push(clone_part(&tokens[tokens.len() - 1]));
        }
        if n == EMBLEM_CARD {
            // An emblem is a `combo_piece` upstream, told apart by its type line alone —
            // and this one points at a printing the catalog doesn't have.
            parts.push(RelatedCard {
                id: "dummy-emblem-0001".to_string(),
                component: Some("combo_piece".to_string()),
                name: Some("Dummy Warden Emblem".to_string()),
                type_line: Some("Emblem — Dummy Warden".to_string()),
            });
        }
        if !parts.is_empty() {
            // The card itself rides its own `all_parts` upstream; keeping that here proves
            // the ingest drops it rather than recommending a card as its own token.
            parts.push(RelatedCard {
                id: card.id.clone(),
                component: Some("combo_piece".to_string()),
                name: Some(card.name.clone()),
                type_line: card.type_line.clone(),
            });
            card.all_parts = Some(parts);
        }
    }
}

fn clone_part(part: &RelatedCard) -> RelatedCard {
    RelatedCard {
        id: part.id.clone(),
        component: part.component.clone(),
        name: part.name.clone(),
        type_line: part.type_line.clone(),
    }
}

/// One seeded commander-set card: `(name, type line, rules text, identity, printed on,
/// EDHREC rank, Commander legality)`.
type CommanderSeed = (
    &'static str,
    &'static str,
    &'static str,
    &'static [&'static str],
    &'static str,
    Option<i32>,
    &'static str,
);

/// The [`COMMANDER_SET`] cards. Their Commander legality is stated, not drawn from
/// [`dummy_legalities`]'s spread, so exactly one is banned. Every name sorts after the base
/// set's `Dummy Black …` / `Dummy Blue …` / `Dummy Green …` cards, so the default
/// (name-ordered) listing's first page — which many suites sample — is unchanged.
const COMMANDER_SEEDS: &[CommanderSeed] = &[
    (
        "Dummy Paragon Archon",
        "Legendary Creature — Archon",
        "Flying",
        &["W", "U"],
        "2019-08-23",
        Some(15),
        "legal",
    ),
    (
        "Dummy Paragon Lich",
        "Legendary Creature — Zombie Warlock",
        "Deathtouch",
        &["B", "G"],
        "2021-04-23",
        Some(220),
        "legal",
    ),
    (
        "Dummy Paragon Fiend",
        "Legendary Creature — Demon",
        "Haste",
        &["B", "R"],
        "2025-03-14",
        Some(980),
        "legal",
    ),
    (
        "Dummy Paragon Sphinx",
        "Legendary Creature — Sphinx",
        "Flying",
        &["W", "U", "B"],
        "2023-02-03",
        Some(64),
        "legal",
    ),
    (
        "Dummy Paragon Warchief",
        "Legendary Creature — Ogre Warrior",
        "Trample",
        &["R", "G"],
        "2019-08-23",
        None,
        "legal",
    ),
    (
        "Dummy Paragon Avatar",
        "Legendary Creature — Avatar",
        "Vigilance",
        &["W", "U", "B", "R", "G"],
        "2025-03-14",
        Some(33),
        "legal",
    ),
    (
        "Dummy Paragon Titan",
        "Legendary Artifact Creature — Golem",
        "Ward {2}",
        &[],
        "2021-04-23",
        Some(120),
        "legal",
    ),
    (
        "Dummy Paragon Sage",
        "Legendary Planeswalker — Sage",
        "Dummy Paragon Sage can be your commander.",
        &["U"],
        "2023-02-03",
        Some(410),
        "legal",
    ),
    (
        "Dummy Paragon Patron",
        "Legendary Enchantment — Background",
        "Commander creatures you own have lifelink.",
        &["W"],
        "2023-02-03",
        None,
        "legal",
    ),
    (
        "Dummy Paragon Barge",
        "Legendary Artifact — Vehicle",
        "Crew 2",
        &["R"],
        "2025-03-14",
        Some(700),
        "legal",
    ),
    (
        "Dummy Paragon Druid",
        "Legendary Creature — Elf Druid",
        "{T}: Add {G}.",
        &["G"],
        "2021-04-23",
        Some(51),
        "legal",
    ),
    (
        "Dummy Paragon Tyrant",
        "Legendary Creature — Horror",
        "Menace",
        &["B"],
        "2019-08-23",
        Some(5),
        "banned",
    ),
    (
        "Dummy Paragon Citadel",
        "Legendary Land",
        "{T}: Add {C}.",
        &[],
        "2019-08-23",
        None,
        "legal",
    ),
];

/// The [`COMMANDER_SET`]'s printings, numbered in [`COMMANDER_SEEDS`] order. The five-colour
/// avatar is the seed's one Game Changer that can lead a deck (the reprinted relic is the
/// other, which can't).
fn commander_cards() -> Vec<ScryfallCard> {
    COMMANDER_SEEDS
        .iter()
        .zip(1..)
        .map(
            |(&(name, type_line, text, identity, printed, rank, legality), n)| {
                let mut card = SeedCard {
                    external_id: card_id(COMMANDER_SET.code, n),
                    oracle_id: Some(format!("dummy-oracle-legend-{n:04}")),
                    name: name.to_string(),
                    set_code: COMMANDER_SET.code,
                    set_name: COMMANDER_SET.name,
                    released: printed,
                    collector_number: n.to_string(),
                    rarity: "mythic",
                    layout: "normal",
                    mana_cost: Some("{4}".to_string()),
                    cmc: Some(4.0),
                    type_line: Some(type_line.to_string()),
                    oracle_text: Some(text.to_string()),
                    colors: identity.iter().map(|c| (*c).to_string()).collect(),
                    prices: dummy_prices(n),
                    card_faces: None,
                }
                .into_scryfall();
                if let Some(legalities) = card.legalities.as_mut().and_then(|l| l.as_object_mut()) {
                    for format in ["commander", "duel", "predh", "oathbreaker"] {
                        legalities.insert(format.to_string(), legality.into());
                    }
                }
                card.edhrec_rank = rank;
                card.game_changer = Some(n == 6);
                card
            },
        )
        .collect()
}

/// The fabricated card list — the single source of truth for what gets seeded.
pub(super) fn dummy_cards() -> Vec<ScryfallCard> {
    let mut cards = Vec::new();

    // Base set: enough numbered cards to paginate, plus a double-faced card and two
    // non-numeric collector numbers for edge coverage.
    for n in 1..=BASE_NUMBERED {
        cards.push(numbered_card(&BASE_SET, n));
    }
    // Base #1 gets its own artwork identity so the art-tag seed has a second,
    // unrelated illustration to tag (`seed_art_tags`).
    cards[0].illustration_id = Some(BASE_ONE_ILLUSTRATION_ID.to_string());
    // The first six base cards get a gameplay identity of their own (issue #683): the
    // combo database keys its pieces by `oracle_id`, so the dummy combos
    // (`spellbook::dummy`) need cards that carry one — a single-printing card otherwise
    // has none here. Distinct ids, so nothing groups as a reprint.
    for (card, oracle_id) in cards.iter_mut().zip(BASE_ORACLE_IDS) {
        card.oracle_id = Some(oracle_id.to_string());
    }
    // Print details on a deterministic handful of the base set's cards (issue #673): the
    // card page renders flavour text, the Reserved List badge, the popularity ranks and the
    // story-spotlight mark off columns no listing carries, so the offline catalog needs
    // both kinds of card — one that has them and one that doesn't.
    cards[0].flavor_text = Some("Dawn breaks over the wall, and the wall holds.".to_string());
    cards[1].flavor_text = Some("Nothing that flies is ever truly lost.".to_string());
    cards[2].flavor_text = Some("Older than the vault it guards.".to_string());
    // A Reserved List stand-in: never to be reprinted, the badge `is:reserved` searches.
    cards[2].reserved = Some(true);
    // Ranked on EDHREC / in Penny Dreadful; every other card stays unranked, so the page
    // has both states offline.
    cards[0].edhrec_rank = Some(42);
    cards[0].penny_rank = Some(310);
    cards[1].edhrec_rank = Some(1204);
    cards[2].edhrec_rank = Some(87);
    cards[2].penny_rank = Some(15);
    // The one story-spotlight card (the planeswalker-symbol frame stamp).
    cards[3].story_spotlight = Some(true);

    // The double-faced card is credited per face, exactly as Scryfall ships one whose faces
    // have different painters: the faces' artists joined in face order with two ids, and an
    // artwork on each face but none at the top level (`map_card` stores the front's), so the
    // artist statistics credit the front painting to Brightwater alone and give Corvid, the
    // back face's painter, the printing only.
    let mut daybound = transform_card(&BASE_SET, BASE_NUMBERED + 1);
    daybound.artist = Some(format!("{} & {}", ARTISTS[2].0, ARTISTS[1].0));
    daybound.artist_ids = Some(
        ARTISTS[2]
            .1
            .iter()
            .chain(ARTISTS[1].1)
            .map(|id| id.to_string())
            .collect(),
    );
    if let Some(faces) = daybound.card_faces.as_mut() {
        for (face, side) in faces.iter_mut().zip(["front", "back"]) {
            face.illustration_id = Some(format!("dummy-illustration-{}-{side}", daybound.id));
        }
    }
    cards.push(daybound);
    // The ★ promo is also the seed's textless, nonfoil-only printing.
    let mut starlit = special_card(&BASE_SET, BASE_NUMBERED + 2, "★", "Dummy Starlit Promo");
    starlit.textless = Some(true);
    starlit.finishes = Some(vec!["nonfoil".to_string()]);
    cards.push(starlit);
    // The prerelease promo carries the promo facts: the promo flag + its promo type, and
    // the seed's one security stamp and watermark.
    let mut prerelease = special_card(&BASE_SET, BASE_NUMBERED + 3, "P1", "Dummy Prerelease Promo");
    prerelease.promo = Some(true);
    prerelease.promo_types = Some(vec!["prerelease".to_string()]);
    prerelease.security_stamp = Some("oval".to_string());
    prerelease.watermark = Some("dummyguild".to_string());
    cards.push(prerelease);
    // A foil-only card (no regular USD price) to exercise the foil-price fallback
    // in the browse views' display and price sort.
    cards.push(foil_only_card(&BASE_SET, BASE_NUMBERED + 4));
    // First printing of a reprinted card (its sibling is in the Universe set below),
    // so the card-detail "other printings" list has something to show offline.
    cards.push(reprint_card(&BASE_SET, BASE_NUMBERED + 5));
    // A Battle: the only card shape with a printed defense box, so the card page's defense
    // row has something to render offline (issue #673).
    cards.push(battle_card(&BASE_SET, BASE_NUMBERED + 6));

    // A second standalone set (a single page).
    for n in 1..=12 {
        cards.push(numbered_card(&UNIVERSE_SET, n));
    }
    // Second printing of the reprinted card, in a different set with a later
    // release date — the newest printing, so it sorts first under the other. It also came
    // in an etched finish, so one seeded card carries the third finish.
    let mut newest_reprint = reprint_card(&UNIVERSE_SET, 13);
    newest_reprint.reprint = Some(true);
    newest_reprint.finishes = Some(vec![
        "nonfoil".to_string(),
        "foil".to_string(),
        "etched".to_string(),
    ]);
    // …and is priced in it, so the etched price tile, the chart's third line and the
    // alert dialog's third finish have a card to show offline (issue #676).
    if let Some(prices) = newest_reprint.prices.as_mut() {
        prices.usd_etched = Some("14.50".to_string());
    }
    cards.push(newest_reprint);

    // A token child set hanging off the base set (exercises set grouping).
    for n in 1..=DUMMY_TOKENS {
        cards.push(token_card(&TOKEN_SET, n));
    }
    // Relate a deterministic slice of the two expansions to those tokens, so the deck page's
    // token panel has something true to show offline (and the e2e suite something to assert
    // against). See [`attach_token_parts`] for the shapes it covers.
    attach_token_parts(&mut cards);

    // A small Secret Lair Drop set so the pinned "Featured" section on both landings has
    // real cards behind its tile offline (its sealed products are in `dummy_products`).
    // The collector numbers 1-6 map (via the committed `sld_drops.json`) to two real drops —
    // "Eldraine Wonderland" (1-5) and "Restless in Peace" (6) — so we give those drops
    // distinct release dates: one still upcoming (a "Releases …" due date) and one already
    // released, exercising the by-drop view's per-drop release date offline.
    for n in 1..=6 {
        let mut card = numbered_card(&SECRET_LAIR_SET, n);
        card.released_at = Some(
            if n <= 5 {
                SECRET_LAIR_UPCOMING_RELEASE
            } else {
                SECRET_LAIR_PAST_RELEASE
            }
            .to_string(),
        );
        cards.push(card);
    }

    // The Zeta Set: two cards in each of its gallery's three treatment sections. Stamped
    // full-art like the real printings, so the by-treatment gate lights up too and a seeded
    // catalog shows the by-drop view winning over it (the SPA's `groupMode`), as it does live.
    for n in ZETA_SECTION_NUMBERS {
        let mut card = numbered_card(&ZETA_SET, n);
        card.full_art = Some(true);
        card.border_color = Some("black".to_string());
        cards.push(card);
    }

    // The reprint statistics' cases, in two sets of their own.
    cards.extend(reprint_watch_cards());
    // The commander set: the commander landscape's offline seed (see [`commander_cards`]).
    cards.extend(commander_cards());
    // The reprinted relic is on the Game Changers list (both printings, as upstream flags a
    // card): a Game Changer that can't lead a deck, beside the avatar that can.
    for card in cards
        .iter_mut()
        .filter(|c| c.oracle_id.as_deref() == Some(REPRINT_ORACLE_ID))
    {
        card.game_changer = Some(true);
    }

    // The guest illustrators, so the artist leaderboard runs past its first page.
    credit_guest_artists(&mut cards);

    // Every other printing gets an artwork identity of its own (the reprint pair and base #1
    // keep theirs, the double-faced card has one per face), so the artist statistics count
    // artworks offline and the art-tag seed has paintings to tag by artist (`seed_art_tags`).
    for card in &mut cards {
        let per_face = card
            .card_faces
            .iter()
            .flatten()
            .any(|face| face.illustration_id.is_some());
        if card.illustration_id.is_none() && !per_face {
            card.illustration_id = Some(format!("dummy-illustration-{}", card.id));
        }
    }

    cards
}

/// The fabricated sets; `card_count` is derived from the seeded cards so it always
/// matches them. Takes the card list (rather than calling [`dummy_cards`] itself) so
/// the seed path builds it only once.
pub(super) fn dummy_sets(cards: &[ScryfallCard]) -> Vec<ScryfallSet> {
    let count = |code: &str| cards.iter().filter(|c| c.set == code).count() as i64;
    [
        &BASE_SET,
        &UNIVERSE_SET,
        &TOKEN_SET,
        &SECRET_LAIR_SET,
        &ZETA_SET,
        &ORIGINS_SET,
        &REMASTERED_SET,
        &COMMANDER_SET,
    ]
    .into_iter()
    .map(|def| ScryfallSet {
        id: format!("dummy-set-{}", def.code),
        code: def.code.to_string(),
        name: def.name.to_string(),
        set_type: Some(def.set_type.to_string()),
        released_at: Some(def.released.to_string()),
        card_count: Some(count(def.code)),
        digital: Some(false),
        icon_svg_uri: None,
        parent_set_code: def.parent.map(str::to_string),
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn set_codes() -> HashSet<String> {
        dummy_sets(&dummy_cards())
            .into_iter()
            .map(|s| s.code)
            .collect()
    }

    #[test]
    fn generators_are_deterministic() {
        let a: Vec<String> = dummy_cards().into_iter().map(|c| c.id).collect();
        let b: Vec<String> = dummy_cards().into_iter().map(|c| c.id).collect();
        assert_eq!(
            a, b,
            "card ids must be stable across calls so reseed is idempotent"
        );
        // Pin concrete values so a change to the id/name scheme is caught, not just
        // within-process equality (which is tautological with no randomness).
        assert_eq!(card_id("dmb", 7), "dummy-dmb-0007");
        let first = &dummy_cards()[0];
        assert_eq!(first.id, "dummy-dmb-0001");
        assert_eq!(first.collector_number, "1");
        assert_eq!(first.name, "Dummy White Sentinel");
    }

    #[test]
    fn external_ids_are_unique() {
        let ids: Vec<String> = dummy_cards().into_iter().map(|c| c.id).collect();
        let unique: HashSet<&String> = ids.iter().collect();
        assert_eq!(
            ids.len(),
            unique.len(),
            "every dummy card needs a unique external id"
        );
    }

    #[test]
    fn every_card_belongs_to_a_seeded_set() {
        let codes = set_codes();
        for card in dummy_cards() {
            assert!(
                codes.contains(&card.set),
                "card {} references unseeded set {}",
                card.id,
                card.set
            );
        }
    }

    #[test]
    fn collector_numbers_unique_within_each_set() {
        for code in set_codes() {
            let mut seen = HashSet::new();
            for card in dummy_cards().into_iter().filter(|c| c.set == code) {
                assert!(
                    seen.insert(card.collector_number.clone()),
                    "duplicate collector number {} in set {code}",
                    card.collector_number,
                );
            }
        }
    }

    #[test]
    fn set_card_count_matches_generated_cards() {
        let cards = dummy_cards();
        for set in dummy_sets(&cards) {
            let n = cards.iter().filter(|c| c.set == set.code).count() as i64;
            assert_eq!(
                set.card_count,
                Some(n),
                "card_count for {} must match seeded cards",
                set.code
            );
        }
    }

    #[test]
    fn base_set_exceeds_one_page() {
        let base = dummy_cards().into_iter().filter(|c| c.set == "dmb").count();
        assert!(
            base > 60,
            "base set ({base}) should exceed one page to exercise pagination"
        );
    }

    #[test]
    fn has_a_multifaced_card() {
        assert!(
            dummy_cards()
                .iter()
                .any(|c| c.card_faces.as_ref().is_some_and(|f| f.len() >= 2)),
            "expected at least one multi-faced card to exercise the faces path",
        );
    }

    #[test]
    fn a_child_set_points_at_its_parent() {
        let sets = dummy_sets(&dummy_cards());
        let codes: HashSet<String> = sets.iter().map(|s| s.code.clone()).collect();
        let child = sets
            .iter()
            .find(|s| s.parent_set_code.is_some())
            .expect("a child set exists");
        let parent = child.parent_set_code.as_ref().unwrap();
        assert!(
            codes.contains(parent),
            "child {}'s parent {parent} must also be seeded",
            child.code
        );
    }

    #[test]
    fn no_card_carries_an_image_url() {
        // The offline guarantee: no image URLs anywhere, so `has_image` is false and
        // the image proxy is never reached.
        for card in dummy_cards() {
            assert!(
                card.image_uris.is_none(),
                "{} must not have a top-level image",
                card.id
            );
            if let Some(faces) = &card.card_faces {
                for face in faces {
                    assert!(
                        face.image_uris.is_none(),
                        "{} face must not have an image",
                        card.id
                    );
                }
            }
        }
    }

    #[test]
    fn some_card_has_a_non_numeric_collector_number() {
        // At least one non-numeric collector number exercises the NULLS-LAST sort.
        assert!(
            dummy_cards().iter().any(|c| c
                .collector_number
                .chars()
                .next()
                .is_some_and(|ch| !ch.is_ascii_digit())),
            "expected a non-numeric collector number",
        );
    }

    #[test]
    fn has_a_foil_only_card() {
        // A card priced only in foil (no regular USD) exercises the browse views'
        // foil-price fallback for both display and the price sort.
        assert!(
            dummy_cards().iter().any(|c| c
                .prices
                .as_ref()
                .is_some_and(|p| p.usd.is_none() && p.usd_foil.is_some())),
            "expected a foil-only card (no usd, has usd_foil)",
        );
    }

    #[test]
    fn the_etched_card_is_priced_in_its_etched_finish() {
        // The one card that comes etched also carries an etched price, so the price tile,
        // the chart's third line and the alert finish picker are exercisable offline; no
        // other card does, so the tile stays hidden everywhere else (issue #676).
        let etched: Vec<_> = dummy_cards()
            .into_iter()
            .filter(|c| c.prices.as_ref().is_some_and(|p| p.usd_etched.is_some()))
            .collect();
        assert_eq!(etched.len(), 1, "exactly one etched-priced card");
        assert!(
            etched[0]
                .finishes
                .as_ref()
                .is_some_and(|f| f.iter().any(|x| x == "etched")),
            "the etched price sits on the card that comes etched",
        );
    }

    #[test]
    fn has_treatment_cards_for_the_by_subtype_view() {
        // At least one showcase card and one borderless card, so a seeded catalog exercises
        // the by-treatment view (issue #282) — has_subtypes lights up and the base set groups
        // into more than just "Normal".
        let cards = dummy_cards();
        assert!(
            cards.iter().any(|c| c
                .frame_effects
                .as_ref()
                .is_some_and(|f| f.iter().any(|e| e == "showcase"))),
            "expected a showcase card",
        );
        assert!(
            cards
                .iter()
                .any(|c| c.border_color.as_deref() == Some("borderless")),
            "expected a borderless card",
        );
    }

    #[test]
    fn zeta_set_cards_land_in_every_gallery_section() {
        // Each of the Zeta Set's three sections gets two seeded cards, resolved through the
        // committed drop snapshot exactly as the by-drop view resolves them — so the offline
        // catalog demonstrates a second drop-grouped set with every section populated.
        let cards: Vec<ScryfallCard> = dummy_cards()
            .into_iter()
            .filter(|c| c.set == "slz")
            .collect();
        assert_eq!(cards.len(), ZETA_SECTION_NUMBERS.len());
        let mut per_section: std::collections::BTreeMap<String, usize> = Default::default();
        for card in &cards {
            let drop = crate::scryfall::drops::drop_for("mtg", "slz", &card.collector_number)
                .unwrap_or_else(|| panic!("slz #{} is in a section", card.collector_number));
            *per_section.entry(drop.title).or_default() += 1;
            // Like the real printings: full-art, so the by-treatment gate lights up as well.
            assert_eq!(card.full_art, Some(true));
        }
        let counts: Vec<(&str, usize)> =
            per_section.iter().map(|(t, n)| (t.as_str(), *n)).collect();
        assert_eq!(
            counts,
            [
                ("Color Banding Cards", 2),
                ("Photocopy Cards", 2),
                ("Photocopy Negatives", 2)
            ]
        );
    }

    /// Every guest credit lands on exactly one printing, and the guests leave the base set to
    /// the three [`ARTISTS`] (whose counts other suites pin).
    #[test]
    fn every_guest_credit_lands_on_one_printing_outside_the_base_set() {
        let cards = dummy_cards();
        let guests: Vec<&ScryfallCard> = cards
            .iter()
            .filter(|c| {
                c.artist_ids
                    .iter()
                    .flatten()
                    .any(|id| id.starts_with("dummy-artist-01"))
            })
            .collect();
        assert_eq!(guests.len(), GUEST_ARTISTS.len());
        for (card, (artist, ids)) in guests.iter().zip(GUEST_ARTISTS) {
            assert!(
                GUEST_ARTIST_SETS.contains(&card.set.as_str()),
                "{}",
                card.id
            );
            assert_eq!(card.artist.as_deref(), Some(*artist));
            assert_eq!(card.artist_ids.as_deref().unwrap_or_default(), *ids);
        }
        let base: HashSet<&str> = cards
            .iter()
            .filter(|c| c.set == BASE_SET.code)
            .filter_map(|c| c.artist.as_deref())
            .flat_map(|credit| credit.split(" & "))
            .collect();
        assert_eq!(
            base,
            HashSet::from(["Dummy Ashgrove", "Dummy Corvid", "Dummy Brightwater"])
        );
    }

    /// The double-faced card carries a per-face credit and per-face artworks, with no
    /// top-level artwork — Scryfall's shape for a card whose faces have different painters.
    #[test]
    fn the_double_faced_card_is_credited_per_face() {
        let card = dummy_cards()
            .into_iter()
            .find(|c| c.layout.as_deref() == Some("transform"))
            .expect("a transform card");
        assert_eq!(
            card.artist.as_deref(),
            Some("Dummy Brightwater & Dummy Corvid")
        );
        assert_eq!(card.artist_ids.as_ref().map(Vec::len), Some(2));
        assert!(card.illustration_id.is_none());
        let faces = card.card_faces.as_ref().unwrap();
        assert!(faces.iter().all(|f| f.illustration_id.is_some()));
    }

    #[test]
    fn seeds_the_print_details_the_card_page_renders() {
        // The card page's print-details block (issue #673) reads columns no listing
        // carries, so the offline catalog has to seed them — and seed *variety*, or the
        // page never shows an unset one.
        let cards = dummy_cards();
        // Every card names an illustrator, in more than one name, so the artist link
        // filters to a subset.
        assert!(
            cards
                .iter()
                .all(|c| c.artist.is_some() && c.frame.is_some())
        );
        let artists: HashSet<&str> = cards.iter().filter_map(|c| c.artist.as_deref()).collect();
        assert!(artists.len() >= 2, "expected more than one seeded artist");
        // Finishes: the default pair, plus a nonfoil-only, a foil-only and an etched card.
        let finishes: HashSet<Vec<String>> =
            cards.iter().filter_map(|c| c.finishes.clone()).collect();
        for expected in [
            vec!["nonfoil".to_string()],
            vec!["foil".to_string()],
            vec![
                "nonfoil".to_string(),
                "foil".to_string(),
                "etched".to_string(),
            ],
        ] {
            assert!(
                finishes.contains(&expected),
                "expected a {expected:?} printing"
            );
        }
        // One Reserved List card, one story spotlight, one promo, one textless, one
        // watermark + security stamp, and some ranked cards.
        assert_eq!(cards.iter().filter(|c| c.reserved == Some(true)).count(), 1);
        assert!(cards.iter().any(|c| c.story_spotlight == Some(true)));
        assert!(cards.iter().any(|c| c.textless == Some(true)));
        assert!(
            cards
                .iter()
                .any(|c| c.promo == Some(true) && c.promo_types.is_some())
        );
        assert!(
            cards
                .iter()
                .any(|c| c.watermark.is_some() && c.security_stamp.is_some())
        );
        assert!(cards.iter().any(|c| c.edhrec_rank.is_some()));
        assert!(cards.iter().any(|c| c.penny_rank.is_some()));
        assert!(cards.iter().any(|c| c.produced_mana.is_some()));
        // Flavour text on some cards but not all (both states must be reachable).
        assert!(cards.iter().any(|c| c.flavor_text.is_some()));
        assert!(cards.iter().any(|c| c.flavor_text.is_none()));
        // External ids (issue #686): every printing has a TCGplayer + Cardmarket id (the
        // buy-list and deep-link paths), the rest land on a subset — both states offline.
        assert!(
            cards
                .iter()
                .all(|c| c.tcgplayer_id.is_some() && c.cardmarket_id.is_some())
        );
        let tcgplayer_ids: HashSet<i32> = cards.iter().filter_map(|c| c.tcgplayer_id).collect();
        assert_eq!(
            tcgplayer_ids.len(),
            cards.len(),
            "TCGplayer ids should be unique"
        );
        for (present, absent) in [
            (
                cards.iter().any(|c| c.multiverse_ids.is_some()),
                cards.iter().any(|c| c.multiverse_ids.is_none()),
            ),
            (
                cards.iter().any(|c| c.mtgo_id.is_some()),
                cards.iter().any(|c| c.mtgo_id.is_none()),
            ),
            (
                cards.iter().any(|c| c.arena_id.is_some()),
                cards.iter().any(|c| c.arena_id.is_none()),
            ),
        ] {
            assert!(
                present && absent,
                "expected both an id-bearing and an id-less printing"
            );
        }
    }

    #[test]
    fn has_a_battle_with_a_defense_on_its_front_face() {
        // A Battle is the one card shape with a printed defense box; Scryfall carries it on
        // the front face, and the ingest folds it up into the top-level column.
        let cards = dummy_cards();
        let battle = cards
            .iter()
            .find(|c| c.layout.as_deref() == Some("battle"))
            .expect("a battle is seeded");
        let faces = battle.card_faces.as_ref().expect("a battle is two-faced");
        assert_eq!(faces[0].defense.as_deref(), Some("5"));
        assert!(faces[1].defense.is_none());
    }

    #[test]
    fn has_a_reprinted_card_across_sets() {
        // A card printed in more than one set, sharing its name and oracle id, so the
        // card-detail "other printings" list (issue #63) has something to show offline.
        let cards = dummy_cards();
        let printings: Vec<&ScryfallCard> = cards
            .iter()
            .filter(|c| c.oracle_id.as_deref() == Some(REPRINT_ORACLE_ID))
            .collect();
        assert!(
            printings.len() >= 2,
            "expected the reprinted card to have multiple printings"
        );
        // Same gameplay object: every printing shares the name...
        let name = &printings[0].name;
        assert!(
            printings.iter().all(|c| &c.name == name),
            "reprint printings must share a name"
        );
        // ...but lives in a distinct set (so they're genuinely "other" printings).
        let sets: HashSet<&str> = printings.iter().map(|c| c.set.as_str()).collect();
        assert!(
            sets.len() >= 2,
            "reprint printings must span at least two sets"
        );
    }
}
