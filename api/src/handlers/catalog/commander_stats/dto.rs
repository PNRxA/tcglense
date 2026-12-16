//! The commander landscape's wire types. Every identity list holds all 32 colour identities
//! in one fixed order (colourless, then by colour count, then WUBRG), each named by its
//! letters (`[]` = colourless). Counts are cards — one per gameplay identity (`oracle_id`),
//! never per printing. An `available: false` section is "the dataset isn't loaded", never
//! "none": its lists are empty and its counts zero, and a reader must say so rather than
//! show the zeros.

use serde::Serialize;

/// The commander landscape of one game: who can lead a Commander deck, in each colour
/// identity and by year; the combo database's shape; and the Game Changers list.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct CommanderLandscape {
    pub commanders: CommanderCounts,
    pub combos: CommanderComboStats,
    pub game_changers: GameChangerList,
}

/// The cards that can be a commander: those the deck rules let lead a `commander`-format
/// deck (a legendary creature, Vehicle or creature-making Spacecraft, a Background, a card
/// that says it "can be your commander", …) **and** that are legal in Commander. Eligible
/// cards the format bans or doesn't allow are counted apart, never in a bucket.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct CommanderCounts {
    /// Commander-legal commanders across every identity.
    pub total: u32,
    /// Eligible to lead, but banned in Commander.
    pub banned: u32,
    /// Eligible by type and text, but not legal in Commander at all (tokens, digital-only
    /// rebalances, Un-cards, art cards, …).
    pub not_legal: u32,
    /// Eligible, but the catalog holds no Commander legality for them — not counted in
    /// `total`. Non-zero with a zero `total` means legality data isn't loaded.
    pub unknown_legality: u32,
    /// Every year (of a card's first printing) from the earliest legal commander's to the
    /// latest's, contiguous; each identity's `by_year` is aligned with it. Empty when no
    /// commander is dated.
    pub years: Vec<i32>,
    /// Legal commanders with no known printing date (in `total`, in no year).
    pub undated: u32,
    /// Whether the catalog carries EDHREC ranks at all. `false` = the popularity data isn't
    /// loaded: every `popular` list is empty because nothing is ranked, not because nothing
    /// is popular.
    pub ranked_available: bool,
    /// The most commanders any identity's `popular` lists.
    pub popular_limit: u32,
    /// All 32 identities, in the fixed order.
    pub identities: Vec<CommanderIdentity>,
}

/// One colour identity's commanders.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct CommanderIdentity {
    /// WUBRG letters, in that order; `[]` is colourless.
    pub identity: Vec<String>,
    /// Commander-legal commanders in this identity.
    pub count: u32,
    /// Eligible but banned in Commander.
    pub banned: u32,
    /// New legal commanders per year of first printing, aligned with `years`.
    pub by_year: Vec<u32>,
    /// Legal commanders with no known printing date.
    pub undated: u32,
    /// The most popular legal commanders by **EDHREC's global rank** (how often a card is
    /// played across every Commander deck), best first, at most `popular_limit`.
    pub popular: Vec<RankedCommander>,
    /// Legal commanders carrying no EDHREC rank (never in `popular`).
    pub unranked: u32,
}

/// A commander named in a popularity list.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct RankedCommander {
    /// A printing to link to (`/api/games/{game}/cards/{card_id}`): the newest, a reversible
    /// printing only when it is the only one.
    pub card_id: String,
    pub name: String,
    /// EDHREC's global rank, 1 = the most played card.
    pub edhrec_rank: i32,
}

/// The Commander Spellbook combo database's shape.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct CommanderComboStats {
    /// Whether any combo data is loaded. `false` = the dataset hasn't been synced (or is
    /// switched off): every count below is zero and means "unknown", never "no combos".
    pub available: bool,
    /// Every combo stored.
    pub total: u32,
    /// How many of them upstream marks legal in Commander (every piece legal).
    pub commander_legal: u32,
    /// Combos per colour identity, all 32 in the fixed order.
    pub by_identity: Vec<ComboIdentityCount>,
    /// Combos per upstream bracket tag (`"C"`, `"R"`, …; `null` = untagged), most first.
    pub by_bracket: Vec<ComboBracketCount>,
    /// The cards that are a piece of the most combos, most first (ties by name), at most
    /// `top_cards_limit`.
    pub top_cards: Vec<ComboCardCount>,
    pub top_cards_limit: u32,
    /// Where the data comes from, for the attribution the source asks for.
    pub source: String,
    pub source_url: String,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct ComboIdentityCount {
    /// WUBRG letters; `[]` is colourless.
    pub identity: Vec<String>,
    pub count: u32,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct ComboBracketCount {
    /// Commander Spellbook's bracket tag as stored; `null` for combos with none.
    pub tag: Option<String>,
    pub count: u32,
}

/// A card and how many combos it is a piece of.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct ComboCardCount {
    /// The card's gameplay identity (Scryfall `oracle_id`).
    pub oracle_id: String,
    /// The name as Commander Spellbook spells it.
    pub name: String,
    /// A printing to link to — the newest the catalog holds; `null` when the catalog has none.
    pub card_id: Option<String>,
    /// Combos it is a piece of.
    pub combos: u32,
}

/// Wizards' **Game Changers** list, as the provider flags it on each card.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct GameChangerList {
    /// Whether the catalog carries the flag at all. `false` = not loaded: an empty list then
    /// means "unknown", never "none".
    pub available: bool,
    /// Every Game Changer (one per card).
    pub total: u32,
    /// By name, at most 200.
    pub cards: Vec<GameChangerCard>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct GameChangerCard {
    /// A printing to link to: the newest, a reversible printing only when it is the only one.
    pub card_id: String,
    pub name: String,
    /// WUBRG letters; `[]` is colourless.
    pub identity: Vec<String>,
    /// Whether it can itself lead a Commander deck (the same rule the counts use).
    pub can_lead: bool,
}
