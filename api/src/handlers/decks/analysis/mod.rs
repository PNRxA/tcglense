//! Deck **analysis** (issue #596): the three questions a deck page — or a CLI, or any
//! API-key consumer — asks about a deck it already has, answered server-side.
//!
//! * **Composition** ([`stats`]) — copies, unique printings, the mana curve, colour
//!   identity, card types, and the hypergeometric draw odds for one card.
//! * **Legality** ([`legality`] + [`rules`]) — the per-card banned/restricted verdict from
//!   the catalog's Scryfall data, composed with the deck-construction rules that judge the
//!   deck as a whole (size, copy limit, command zone, colour identity).
//! * **Goldfish** ([`goldfish`]) — an opening hand, London mulligans, and a draw step.
//! * **Bracket** ([`bracket`]) — where a Commander deck sits on Wizards' 1–5 power ladder,
//!   read off the cards. Legality asks "may you play this"; the bracket asks "who should
//!   you play it against", which is why it is a separate read with its own vocabulary.
//! * **Tokens** ([`tokens`]) — the tokens and emblems the deck's cards make, which is what a
//!   player has to bring to a game *besides* the deck. Consults the catalog again rather
//!   than folding what the deck already loaded.
//! * **Roles** ([`roles`]) — how many pieces of ramp, draw, removal, wipes, counters, tutors,
//!   recursion and protection the deck holds, read off each card's rules text through the
//!   same clause grammar the bracket's signals use ([`signals`]), issue #671.
//! * **Mana base** ([`mana`]) — the colour pips the deck's spells ask for against the
//!   sources its library holds, judged by Frank Karsten's source counts, so "do I have
//!   enough blue for `UU` on turn two" is answered rather than guessed.
//! * **Pricing** ([`pricing`]) — where the money is: every row priced as held, the cheapest
//!   printing of its card at the row's own finish split, and what swapping would save. The
//!   other read that goes back to the catalog (for the sibling printings).
//! * **Group odds** ([`odds`]) — the exact chance that several conditions on groups of cards
//!   (names, lands, a role, a section) all hold after N cards seen, issue #763.
//! * **Combos** ([`combos`]) — which Commander Spellbook combos the deck can assemble and
//!   which it is one card short of, read off the synced combo database by oracle id
//!   (issue #683). A third read that goes back to the DB, for the combo tables.
//!
//! All three used to live in the SPA (`web/src/lib/deckStats.ts`, `legality.ts`,
//! `deckRules.ts`) and were unreachable from anything but a browser. They are the same
//! algorithms, moved whole: the SPA now renders what these endpoints return, and the CLI
//! and public API get the analysis for free. The vocabulary the *presentation* needs —
//! a status's label and colour, the format select's option list — stays client-side,
//! because that is a rendering concern and not an answer about the deck.
//!
//! Two design notes worth keeping:
//!
//! * These live on the **deck** surface (`/api/decks/{game}/{deck_id}/…`), beside `export`
//!   and `needed`, rather than under the `/api/tools` play-aid namespace. A tool there is
//!   backed by rows of its own (a life session); these are pure reads *of a deck*, so the
//!   deck owns them and `load_deck` already proves the caller may see it.
//! * Every one of them is a **`GET`**. They write nothing, so a read-only `tcgl_` key must
//!   be able to call them — and a goldfish hand a client can't reproduce with `curl` would
//!   defeat the point of moving it here. State the goldfish carries (the seed, how many
//!   mulligans, what was bottomed) rides in the query string instead of a table.
//!
//! Each read is mirrored on the public-sharing surface for a deck whose owner shared it
//! (`/api/u/{handle}/decks/{deck_id}/…`, see [`crate::handlers::sharing::decks`]); the
//! mirrors call the same three `analyse_*` entry points below, so a public deck and its
//! owner's copy can never disagree.

use std::collections::BTreeMap;

use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder};

use crate::entities::prelude::{Card, DeckCard, DeckSection};
use crate::entities::{card, deck_card, deck_section};
use crate::error::AppError;
use crate::handlers::shared::dto::{parse_faces, parse_legalities, split_csv};
use crate::scryfall::model::StoredPart;
use crate::state::AppState;

use super::DeckSectionResponse;

pub(crate) mod bracket;
pub(crate) mod combos;
pub(crate) mod formats;
pub(crate) mod goldfish;
pub(crate) mod legality;
pub(crate) mod mana;
pub(crate) mod odds;
pub(crate) mod pricing;
pub(crate) mod read;
pub(crate) mod roles;
pub(crate) mod rules;
pub(super) mod signals;
pub(crate) mod stats;
pub(crate) mod suggestions;
pub(crate) mod tokens;

pub use formats::{__path_list_deck_formats, list_deck_formats};
pub use read::{
    __path_deck_bracket, __path_deck_combos, __path_deck_goldfish, __path_deck_legality,
    __path_deck_mana, __path_deck_odds, __path_deck_pricing, __path_deck_roles, __path_deck_stats,
    __path_deck_suggestions, __path_deck_tokens, deck_bracket, deck_combos, deck_goldfish,
    deck_legality, deck_mana, deck_odds, deck_pricing, deck_roles, deck_stats, deck_suggestions,
    deck_tokens,
};
// The owner's-deck cores behind those handlers (`load_deck` + load + analyse), shared with
// the MCP deck tools so an assistant reads the analysis the deck page shows.
pub(crate) use read::{
    owned_deck_bracket, owned_deck_combos, owned_deck_commander_tokens, owned_deck_goldfish,
    owned_deck_legality, owned_deck_mana, owned_deck_odds, owned_deck_pricing, owned_deck_roles,
    owned_deck_stats, owned_deck_suggestions_body, owned_deck_tokens,
};

// The public-sharing mirrors (`/api/u/{handle}/decks/{deck_id}/…`) drive these directly, so
// a shared deck's analysis is the identical computation the owner sees.
pub(crate) use bracket::{DeckBracketEstimate, analyse_bracket};
pub(crate) use combos::{DeckCombos, analyse_combos};
pub(crate) use goldfish::{GoldfishHand, GoldfishParams, analyse_goldfish};
pub(crate) use legality::{DeckLegality, analyse_legality};
pub(crate) use mana::{DeckManaBase, analyse_mana};
pub(crate) use odds::{DeckGroupOdds, OddsParams, OddsRequest, analyse_odds};
pub(crate) use pricing::{DeckPricing, analyse_pricing};
pub(crate) use roles::{DeckRoles, analyse_roles};
pub(crate) use stats::{DeckAnalytics, StatsParams, analyse_stats};
pub(crate) use suggestions::{DeckSuggestions, analyse_suggestions};
pub(crate) use tokens::{CommanderTokens, DeckTokens, analyse_commander_tokens, analyse_tokens};

/// Everything the analysis reads off one catalog row, extracted once per deck card so the
/// pure modules below never touch a `card::Model`, a JSON blob, or a comma-joined column.
///
/// Two type lines, deliberately: composition counts a card's types off the **case-kept**
/// `type_line` (word-exact, `Creature` / `Land` / …), while the construction rules read a
/// **lowercased front face**, so a transforming commander still reads as legendary. That
/// difference is the SPA's, preserved rather than quietly unified — the two answer
/// different questions, and reconciling them here would change verdicts while moving code.
/// Both fall back to the first stored face when the top level has no line: a
/// `reversible_card` printing ("Sol Ring // Sol Ring") stores its type line, mana cost and
/// mana value per face only, and without the fallback it would bucket as "Other", leave
/// the curve, and a reversible land would not count as a land.
#[derive(Clone, Debug)]
pub(crate) struct CardFacts {
    /// Provider external id — what the wire and the goldfish `bottom` list address.
    pub id: String,
    /// Gameplay identity shared across printings (Scryfall `oracle_id`) — what the combo
    /// database keys its pieces by; `None` on a row that has none (a token).
    pub oracle_id: Option<String>,
    pub name: String,
    /// The stored top-level type line, else the first face's, untouched otherwise
    /// (composition splits this itself).
    pub type_line: Option<String>,
    /// Front face only, lowercased, falling back to the first face's line.
    pub front_type_line: String,
    /// Rules text, falling back to the faces joined by newlines when the top level is
    /// null (Scryfall leaves it null on multi-faced cards).
    pub oracle_text: String,
    /// Whether the row carries a printed **power/toughness box** — rule 903.3's own phrase.
    /// Every creature has one, and so does a card that merely *becomes* one: a Vehicle, and
    /// a Spacecraft whose station ability turns it into an artifact creature. A Spacecraft
    /// that never becomes one carries no box, which is the whole difference between a
    /// legendary Spacecraft that may lead a deck and one that may not.
    pub has_power_toughness_box: bool,
    pub color_identity: Vec<String>,
    /// The stored `cmc`, else — for a row whose top level has none (a `reversible_card`
    /// printing) — the mana value this module's cost reader takes off the first face's
    /// `mana_cost` (`""`, a land's, is 0). Scryfall's own per-face `cmc` is not stored, so
    /// that fallback is the reader's value, with its conservative gaps: a symbol it does
    /// not know (`{S}`, `{HW}`) is left out. No face with a cost stays `None`.
    pub cmc: Option<f64>,
    /// Per-format legality object, or `None` when the row carries no legality data —
    /// which is "unknown", never "illegal".
    pub legalities: Option<BTreeMap<String, String>>,
    /// Whether the card is on Wizards' **Game Changers** list, as the provider publishes
    /// it. `None` is "the row carries no such datum", which the bracket estimate reads as
    /// "not one" rather than guessing.
    pub game_changer: Option<bool>,
    /// The tokens and emblems this printing makes, as the catalog stored them. `None` is
    /// **"not checked yet"** — a row imported before `cards.token_parts` existed — and an
    /// empty list is "makes none"; [`tokens`] is the one reader that tells them apart, and
    /// it must keep doing so (see [`crate::scryfall::map::token_parts`]).
    pub token_parts: Option<Vec<StoredPart>>,
    /// The printed mana cost, `{1}{B}{B}`-style — the top level, falling back to the first
    /// face's for a transforming or modal double-faced card (Scryfall leaves the top level
    /// null there). A split card carries both halves joined by ` // `; [`mana`] reads the
    /// front half only.
    pub mana_cost: Option<String>,
    /// The colours of mana this card can produce (`W`/`U`/`B`/`R`/`G`/`C`), as the catalog
    /// stored them. `None` is **"not checked yet"** — a row not rewritten since
    /// `scryfall::map` started storing an empty list as `""` rather than NULL — and an empty
    /// list is "produces none"; [`mana`] is the reader that tells them apart, and it must keep
    /// doing so (the same stance `token_parts` takes above).
    pub produced_mana: Option<Vec<String>>,
}

impl CardFacts {
    /// A card with nothing known about it — no name, no text, no data. What a reader builds
    /// when it has only one column to judge by (the suggestions scan hands the per-card
    /// legality check a legality object and nothing else).
    pub(crate) fn empty() -> Self {
        Self {
            id: String::new(),
            oracle_id: None,
            name: String::new(),
            type_line: None,
            front_type_line: String::new(),
            oracle_text: String::new(),
            has_power_toughness_box: false,
            color_identity: Vec::new(),
            cmc: None,
            legalities: None,
            game_changer: None,
            token_parts: None,
            mana_cost: None,
            produced_mana: None,
        }
    }
}

/// The catalog columns [`CardFacts`] is built from, borrowed off a full `card::Model` or a
/// narrow select alike ([`FACTS_COLUMNS`] lists them), so every reader — the deck analysis and
/// the catalog-wide scans that judge rows by the deck rules — goes through the one
/// [`CardFacts::from_columns`] and the rules see exactly the same inputs.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FactsColumns<'a> {
    pub external_id: &'a str,
    pub oracle_id: Option<&'a str>,
    pub name: &'a str,
    pub type_line: Option<&'a str>,
    pub oracle_text: Option<&'a str>,
    pub power: Option<&'a str>,
    pub toughness: Option<&'a str>,
    pub card_faces: Option<&'a str>,
    pub color_identity: Option<&'a str>,
    pub cmc: Option<f64>,
    pub legalities: Option<&'a str>,
    pub game_changer: Option<bool>,
    pub token_parts: Option<&'a str>,
    pub mana_cost: Option<&'a str>,
    pub produced_mana: Option<&'a str>,
}

/// Every `cards` column [`FactsColumns`] carries — what a narrow select must read to build a
/// [`CardFacts`] (the commander landscape's narrow scan is pinned to build the same facts as
/// the full row: `commander_stats::load` tests).
pub(crate) const FACTS_COLUMNS: [card::Column; 15] = [
    card::Column::ExternalId,
    card::Column::OracleId,
    card::Column::Name,
    card::Column::TypeLine,
    card::Column::OracleText,
    card::Column::Power,
    card::Column::Toughness,
    card::Column::CardFaces,
    card::Column::ColorIdentity,
    card::Column::Cmc,
    card::Column::Legalities,
    card::Column::GameChanger,
    card::Column::TokenParts,
    card::Column::ManaCost,
    card::Column::ProducedMana,
];

impl<'a> From<&'a card::Model> for FactsColumns<'a> {
    fn from(m: &'a card::Model) -> Self {
        Self {
            external_id: &m.external_id,
            oracle_id: m.oracle_id.as_deref(),
            name: &m.name,
            type_line: m.type_line.as_deref(),
            oracle_text: m.oracle_text.as_deref(),
            power: m.power.as_deref(),
            toughness: m.toughness.as_deref(),
            card_faces: m.card_faces.as_deref(),
            color_identity: m.color_identity.as_deref(),
            cmc: m.cmc,
            legalities: m.legalities.as_deref(),
            game_changer: m.game_changer,
            token_parts: m.token_parts.as_deref(),
            mana_cost: m.mana_cost.as_deref(),
            produced_mana: m.produced_mana.as_deref(),
        }
    }
}

impl From<&card::Model> for CardFacts {
    fn from(m: &card::Model) -> Self {
        Self::from_columns(FactsColumns::from(m))
    }
}

impl CardFacts {
    /// The one constructor: everything the analysis reads, off the catalog columns.
    pub(crate) fn from_columns(m: FactsColumns<'_>) -> Self {
        let faces = parse_faces(m.card_faces);
        let front_type_line = m
            .type_line
            .map(str::to_owned)
            .or_else(|| faces.first().and_then(|f| f.type_line.clone()))
            .unwrap_or_default()
            .split("//")
            .next()
            .unwrap_or_default()
            .to_lowercase();
        let oracle_text = m.oracle_text.map(str::to_owned).unwrap_or_else(|| {
            faces
                .iter()
                .map(|f| f.oracle_text.clone().unwrap_or_default())
                .collect::<Vec<_>>()
                .join("\n")
        });

        // Read with the same faces fallback the type line above uses: Scryfall leaves the
        // top level null on some multi-faced cards and puts the box on the face.
        let has_power_toughness_box = (m.power.is_some() && m.toughness.is_some())
            || faces
                .first()
                .is_some_and(|f| f.power.is_some() && f.toughness.is_some());

        Self {
            id: m.external_id.to_owned(),
            oracle_id: m.oracle_id.map(str::to_owned),
            name: m.name.to_owned(),
            type_line: m
                .type_line
                .map(str::to_owned)
                .or_else(|| faces.first().and_then(|f| f.type_line.clone())),
            front_type_line,
            oracle_text,
            has_power_toughness_box,
            color_identity: split_csv(m.color_identity.map(str::to_owned)),
            cmc: m.cmc.or_else(|| {
                faces
                    .first()
                    .and_then(|f| f.mana_cost.as_deref())
                    .map(|cost| mana::mana_value_of(cost) as f64)
            }),
            legalities: parse_legalities(m.legalities),
            game_changer: m.game_changer,
            // A column that is present but unparseable is treated as absent — "unknown",
            // never "makes none", the same stance `parse_legalities` takes above.
            token_parts: m
                .token_parts
                .and_then(|json| serde_json::from_str(json).ok()),
            mana_cost: m
                .mana_cost
                .map(str::to_owned)
                .or_else(|| faces.first().and_then(|f| f.mana_cost.clone())),
            // `split_csv` reads the stored `""` as an empty list, which is exactly the
            // "checked, produces nothing" answer — only a NULL column stays `None`.
            produced_mana: m.produced_mana.map(|csv| split_csv(Some(csv.to_owned()))),
        }
    }
}

/// One deck card as the analysis sees it: the catalog facts plus which section it sits in
/// and how many copies of it are there.
#[derive(Clone, Debug)]
pub(crate) struct AnalysisEntry {
    pub facts: CardFacts,
    pub section_id: i32,
    pub quantity: i32,
    pub foil_quantity: i32,
}

impl AnalysisEntry {
    /// Copies, floored at zero — what composition and the construction rules count.
    pub(crate) fn copies(&self) -> i64 {
        i64::from(self.quantity)
            .saturating_add(i64::from(self.foil_quantity))
            .max(0)
    }

    /// Copies **unfloored**, which is what the per-card legality fold has always summed.
    /// Identical for every row a healthy database can produce; kept distinct so the port
    /// changes no verdict it didn't mean to.
    pub(crate) fn signed_copies(&self) -> i64 {
        i64::from(self.quantity).saturating_add(i64::from(self.foil_quantity))
    }
}

/// One card **name** folded across every section and printing it appears in — the unit the
/// bracket, the mana base and the role counts all count by, so a card held in two arts is one
/// Game Changer, one source, one spell to cast, one piece of removal, rather than two. (The
/// copy limit is not one of them: `rules` folds by card identity, so a reversible
/// `Name // Name` printing counts with its card — see `rules::CardFold`.)
pub(super) struct NameFold<'a> {
    pub facts: &'a CardFacts,
    /// The **smallest** external id among the name's printings, for keys and links — not the
    /// first in row order: a precon and the deck copied from it load their rows in different
    /// orders, and the two must answer byte-identically (the rule the token fold applies).
    pub card_id: String,
    /// Copies across every folded row.
    pub copies: i64,
}

/// Fold `entries` by card name, in first-seen order, dropping rows holding no copies.
pub(super) fn fold_by_name<'a>(entries: &[&'a AnalysisEntry]) -> Vec<NameFold<'a>> {
    let mut folds: Vec<NameFold<'a>> = Vec::new();
    let mut index_by_name: std::collections::HashMap<&str, usize> =
        std::collections::HashMap::new();
    for entry in entries {
        let copies = entry.copies();
        if copies == 0 {
            continue;
        }
        match index_by_name.get(entry.facts.name.as_str()) {
            Some(&index) => {
                folds[index].copies += copies;
                if entry.facts.id < folds[index].card_id {
                    folds[index].card_id = entry.facts.id.clone();
                }
            }
            None => {
                index_by_name.insert(entry.facts.name.as_str(), folds.len());
                folds.push(NameFold {
                    facts: &entry.facts,
                    card_id: entry.facts.id.clone(),
                    copies,
                });
            }
        }
    }
    folds
}

/// A deck loaded for analysis: its sections in display order, and every card in it whose
/// catalog row still exists.
pub(crate) struct DeckAnalysisInput {
    pub sections: Vec<DeckSectionResponse>,
    pub entries: Vec<AnalysisEntry>,
}

impl DeckAnalysisInput {
    /// The deck **proper** — everything outside a maybeboard section (issue #570). Every
    /// reader that answers "what is this deck" splits here.
    pub(crate) fn deck_proper(&self) -> Vec<&AnalysisEntry> {
        let maybeboard: std::collections::HashSet<i32> = self
            .sections
            .iter()
            .filter(|s| s.is_maybeboard)
            .map(|s| s.id)
            .collect();
        self.entries
            .iter()
            .filter(|e| !maybeboard.contains(&e.section_id))
            .collect()
    }

    /// The entries whose section is in `ids`, in the deck's own row order.
    pub(crate) fn in_sections(&self, ids: &[i32]) -> Vec<&AnalysisEntry> {
        let wanted: std::collections::HashSet<i32> = ids.iter().copied().collect();
        self.entries
            .iter()
            .filter(|e| wanted.contains(&e.section_id))
            .collect()
    }

    /// The same selection as [`Self::in_sections`], as **row indices** — what the goldfish
    /// needs, since a drawn slot has to find its catalog model in the parallel row vector.
    pub(crate) fn row_indices_in_sections(&self, ids: &[i32]) -> Vec<usize> {
        let wanted: std::collections::HashSet<i32> = ids.iter().copied().collect();
        self.entries
            .iter()
            .enumerate()
            .filter(|(_, e)| wanted.contains(&e.section_id))
            .map(|(index, _)| index)
            .collect()
    }
}

/// Load a deck's sections and cards for analysis.
///
/// Ordered by card name then deck-card id, the same ordering `deck_detail` returns, so a
/// goldfish shuffle is seeded from a stable sequence regardless of insertion order — a
/// seed that produced a hand yesterday reproduces it today. A deck card whose catalog row
/// is gone (a re-import) is LEFT-joined to `None` and skipped, exactly as every other deck
/// reader does.
pub(crate) async fn load_analysis(
    state: &AppState,
    deck_id: i32,
) -> Result<DeckAnalysisInput, AppError> {
    let sections: Vec<DeckSectionResponse> = DeckSection::find()
        .filter(deck_section::Column::DeckId.eq(deck_id))
        .order_by_asc(deck_section::Column::Position)
        .order_by_asc(deck_section::Column::Id)
        .all(&state.db)
        .await?
        .into_iter()
        .map(DeckSectionResponse::from)
        .collect();

    let rows: Vec<(deck_card::Model, Option<card::Model>)> = DeckCard::find()
        .find_also_related(Card)
        .filter(deck_card::Column::DeckId.eq(deck_id))
        .order_by_asc(card::Column::Name)
        .order_by_asc(deck_card::Column::Id)
        .all(&state.db)
        .await?;

    let entries = rows
        .into_iter()
        .filter_map(|(item, card)| {
            card.map(|c| AnalysisEntry {
                facts: CardFacts::from(&c),
                section_id: item.section_id,
                quantity: item.quantity,
                foil_quantity: item.foil_quantity,
            })
        })
        .collect();

    Ok(DeckAnalysisInput { sections, entries })
}

/// Load a deck's analysis input **and** keep the catalog rows, for the goldfish reader —
/// it hands drawn cards back on the wire as full card payloads, so it needs the models the
/// facts were derived from.
pub(crate) async fn load_analysis_with_cards(
    state: &AppState,
    deck_id: i32,
) -> Result<(DeckAnalysisInput, Vec<card::Model>), AppError> {
    let sections: Vec<DeckSectionResponse> = DeckSection::find()
        .filter(deck_section::Column::DeckId.eq(deck_id))
        .order_by_asc(deck_section::Column::Position)
        .order_by_asc(deck_section::Column::Id)
        .all(&state.db)
        .await?
        .into_iter()
        .map(DeckSectionResponse::from)
        .collect();

    let rows: Vec<(deck_card::Model, Option<card::Model>)> = DeckCard::find()
        .find_also_related(Card)
        .filter(deck_card::Column::DeckId.eq(deck_id))
        .order_by_asc(card::Column::Name)
        .order_by_asc(deck_card::Column::Id)
        .all(&state.db)
        .await?;

    let mut entries = Vec::with_capacity(rows.len());
    let mut models = Vec::with_capacity(rows.len());
    for (item, card) in rows {
        let Some(c) = card else { continue };
        entries.push(AnalysisEntry {
            facts: CardFacts::from(&c),
            section_id: item.section_id,
            quantity: item.quantity,
            foil_quantity: item.foil_quantity,
        });
        models.push(c);
    }

    Ok((DeckAnalysisInput { sections, entries }, models))
}

/// Builders the module's own unit tests construct decks with, so a test names only the
/// facts its case is about.
#[cfg(test)]
pub(crate) mod test_fixtures {
    use super::*;

    /// A card with nothing set but its id and name.
    pub(crate) fn card(id: &str, name: &str) -> CardFacts {
        CardFacts {
            id: id.to_string(),
            oracle_id: None,
            name: name.to_string(),
            ..CardFacts::empty()
        }
    }

    impl CardFacts {
        pub(crate) fn type_line(mut self, line: &str) -> Self {
            self.front_type_line = line.split("//").next().unwrap_or_default().to_lowercase();
            self.type_line = Some(line.to_string());
            self
        }

        pub(crate) fn oracle(mut self, text: &str) -> Self {
            self.oracle_text = text.to_string();
            self
        }

        /// Rule 903.3's printed power/toughness box — what a Vehicle carries, and what a
        /// Spacecraft carries only when it becomes a creature.
        pub(crate) fn power_toughness_box(mut self) -> Self {
            self.has_power_toughness_box = true;
            self
        }

        /// Colour identity as the catalog stores it — a comma-joined list.
        pub(crate) fn colors(mut self, csv: &str) -> Self {
            self.color_identity = split_csv(Some(csv.to_string()));
            self
        }

        pub(crate) fn cmc(mut self, value: f64) -> Self {
            self.cmc = Some(value);
            self
        }

        pub(crate) fn legal(mut self, format: &str, status: &str) -> Self {
            self.legalities
                .get_or_insert_with(BTreeMap::new)
                .insert(format.to_string(), status.to_string());
            self
        }

        pub(crate) fn game_changer(mut self, value: bool) -> Self {
            self.game_changer = Some(value);
            self
        }

        /// The tokens this printing makes: `(referenced printing id, name, type line)`.
        /// Setting it at all marks the row **checked** — a card built without this reads as
        /// "not checked yet", which is a different answer.
        pub(crate) fn tokens(mut self, parts: &[(&str, &str, &str)]) -> Self {
            self.token_parts = Some(
                parts
                    .iter()
                    .map(|(id, name, type_line)| StoredPart {
                        id: (*id).to_string(),
                        name: (*name).to_string(),
                        type_line: Some((*type_line).to_string()),
                    })
                    .collect(),
            );
            self
        }

        /// A printing the catalog has checked and which makes nothing.
        pub(crate) fn no_tokens(mut self) -> Self {
            self.token_parts = Some(Vec::new());
            self
        }

        /// The printed mana cost, Scryfall-style (`{1}{B}{B}`).
        pub(crate) fn mana_cost(mut self, cost: &str) -> Self {
            self.mana_cost = Some(cost.to_string());
            self
        }

        /// The colours this card produces, as the catalog stores them (`"W,U"`). Setting it
        /// marks the row **checked**; `""` is "checked, produces nothing".
        pub(crate) fn produces(mut self, csv: &str) -> Self {
            self.produced_mana = Some(split_csv(Some(csv.to_string())));
            self
        }
    }

    /// One deck row: `entry(card_id, name, section_id, quantity, foil_quantity)`.
    pub(crate) fn entry(
        id: &str,
        name: &str,
        section_id: i32,
        quantity: i32,
        foil_quantity: i32,
    ) -> AnalysisEntry {
        AnalysisEntry {
            facts: card(id, name),
            section_id,
            quantity,
            foil_quantity,
        }
    }

    impl AnalysisEntry {
        pub(crate) fn type_line(mut self, line: &str) -> Self {
            self.facts = self.facts.type_line(line);
            self
        }
        pub(crate) fn oracle(mut self, text: &str) -> Self {
            self.facts = self.facts.oracle(text);
            self
        }
        pub(crate) fn power_toughness_box(mut self) -> Self {
            self.facts = self.facts.power_toughness_box();
            self
        }
        pub(crate) fn colors(mut self, csv: &str) -> Self {
            self.facts = self.facts.colors(csv);
            self
        }
        pub(crate) fn cmc(mut self, value: f64) -> Self {
            self.facts = self.facts.cmc(value);
            self
        }
        pub(crate) fn legal(mut self, format: &str, status: &str) -> Self {
            self.facts = self.facts.legal(format, status);
            self
        }
        pub(crate) fn game_changer(mut self, value: bool) -> Self {
            self.facts = self.facts.game_changer(value);
            self
        }
        pub(crate) fn tokens(mut self, parts: &[(&str, &str, &str)]) -> Self {
            self.facts = self.facts.tokens(parts);
            self
        }
        pub(crate) fn no_tokens(mut self) -> Self {
            self.facts = self.facts.no_tokens();
            self
        }
        pub(crate) fn mana_cost(mut self, cost: &str) -> Self {
            self.facts = self.facts.mana_cost(cost);
            self
        }
        pub(crate) fn produces(mut self, csv: &str) -> Self {
            self.facts = self.facts.produces(csv);
            self
        }
    }

    pub(crate) fn section(id: i32, name: &str, is_maybeboard: bool) -> DeckSectionResponse {
        DeckSectionResponse {
            id,
            name: name.to_string(),
            position: id,
            is_maybeboard,
        }
    }

    pub(crate) fn deck(
        sections: Vec<DeckSectionResponse>,
        entries: Vec<AnalysisEntry>,
    ) -> DeckAnalysisInput {
        DeckAnalysisInput { sections, entries }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::card_model;

    /// Scryfall leaves the top-level `type_line` and `oracle_text` null on some multi-faced
    /// cards and puts them on the faces, and `scryfall::map` stores that verbatim — so the
    /// faces fallback is the only thing standing between a transforming commander and a
    /// deck reported illegal because its commander read as typeless. Nothing else in the
    /// suite exercises it: every other fixture sets the top-level fields directly.
    #[test]
    fn card_facts_fall_back_to_the_faces() {
        let faces = serde_json::json!([
            {
                "name": "Delver of Secrets",
                "type_line": "Legendary Creature — Human Wizard",
                "oracle_text": "At the beginning of your upkeep, look at the top card."
            },
            { "name": "Insectile Aberration", "type_line": "Creature — Human Insect", "oracle_text": "Flying" }
        ])
        .to_string();
        let model = card::Model {
            type_line: None,
            oracle_text: None,
            card_faces: Some(faces),
            ..card_model(1)
        };

        let facts = CardFacts::from(&model);
        assert_eq!(facts.front_type_line, "legendary creature — human wizard");
        assert!(facts.oracle_text.contains("beginning of your upkeep"));
        assert!(
            facts.oracle_text.contains("Flying"),
            "both faces' rules text joins, so a back-face keyword still reads"
        );
        // Composition's case-kept line takes the same faces fallback, unsplit and unlowered.
        assert_eq!(
            facts.type_line.as_deref(),
            Some("Legendary Creature — Human Wizard")
        );
    }

    /// The top level wins when it is present, faces or no faces.
    #[test]
    fn card_facts_prefer_the_top_level_line() {
        let model = card::Model {
            type_line: Some("Creature — Bear // Land".to_string()),
            oracle_text: Some("Vigilance".to_string()),
            card_faces: Some(
                serde_json::json!([{ "type_line": "Land", "oracle_text": "Tap for {G}." }])
                    .to_string(),
            ),
            ..card_model(2)
        };
        let facts = CardFacts::from(&model);
        assert_eq!(facts.front_type_line, "creature — bear ");
        assert_eq!(facts.oracle_text, "Vigilance");
    }

    /// Rule 903.3's power/toughness box decides whether a legendary Spacecraft may lead a
    /// deck, so it reads off the row with the same faces fallback the type line uses — and a
    /// card printed without one has to stay without one.
    #[test]
    fn the_power_toughness_box_reads_off_the_row_or_its_faces() {
        let vehicle = card::Model {
            type_line: Some("Legendary Artifact — Vehicle".to_string()),
            power: Some("8".to_string()),
            toughness: Some("8".to_string()),
            ..card_model(3)
        };
        assert!(CardFacts::from(&vehicle).has_power_toughness_box);

        let spacecraft = card::Model {
            type_line: Some("Legendary Artifact — Spacecraft".to_string()),
            power: None,
            toughness: None,
            ..card_model(4)
        };
        assert!(!CardFacts::from(&spacecraft).has_power_toughness_box);

        let two_faced = card::Model {
            type_line: None,
            power: None,
            toughness: None,
            card_faces: Some(
                serde_json::json!([
                    { "type_line": "Legendary Creature — Human", "power": "2", "toughness": "3" },
                    { "type_line": "Legendary Creature — Werewolf", "power": "4", "toughness": "5" }
                ])
                .to_string(),
            ),
            ..card_model(5)
        };
        assert!(CardFacts::from(&two_faced).has_power_toughness_box);
    }

    /// A `reversible_card` printing as `scryfall::map` stores it: no top-level type line,
    /// mana cost or mana value — those live on its two identical faces only.
    fn reversible(id: i32, type_line: &str, mana_cost: &str) -> card::Model {
        let face = serde_json::json!({
            "name": "Face",
            "type_line": type_line,
            "mana_cost": mana_cost,
        });
        card::Model {
            type_line: None,
            cmc: None,
            mana_cost: None,
            card_faces: Some(serde_json::json!([face, face]).to_string()),
            ..card_model(id)
        }
    }

    /// The type line and mana value fall back to the first face, so a reversible printing
    /// keeps its type and its place on the curve; a face's `""` cost (a land) is 0.
    #[test]
    fn a_reversible_printing_reads_its_type_and_mana_value_off_the_first_face() {
        let sol_ring = CardFacts::from(&reversible(1, "Artifact", "{1}"));
        assert_eq!(sol_ring.type_line.as_deref(), Some("Artifact"));
        assert_eq!(sol_ring.cmc, Some(1.0));
        assert_eq!(sol_ring.mana_cost.as_deref(), Some("{1}"));

        let land = CardFacts::from(&reversible(2, "Land", ""));
        assert_eq!(land.type_line.as_deref(), Some("Land"));
        assert_eq!(land.cmc, Some(0.0));
    }

    /// The top level wins over the faces, and a row with neither stays `None`.
    #[test]
    fn a_top_level_mana_value_wins_and_no_faces_stay_unknown() {
        let model = card::Model {
            type_line: Some("Creature — Bear".to_string()),
            cmc: Some(2.0),
            ..reversible(3, "Artifact", "{7}")
        };
        let facts = CardFacts::from(&model);
        assert_eq!(facts.type_line.as_deref(), Some("Creature — Bear"));
        assert_eq!(facts.cmc, Some(2.0));

        let bare = CardFacts::from(&card_model(4));
        assert_eq!(bare.type_line, None);
        assert_eq!(bare.cmc, None);

        // A face without a cost at all is not read as a free spell.
        let costless = card::Model {
            card_faces: Some(serde_json::json!([{ "type_line": "Artifact" }]).to_string()),
            ..card_model(5)
        };
        assert_eq!(CardFacts::from(&costless).cmc, None);
    }

    /// End to end through composition and the mana base: the reversible artifact lands in
    /// its type bucket and on the curve, and the reversible land counts as a land.
    #[test]
    fn a_reversible_printing_is_composed_and_counted_like_its_card() {
        let row = |model: card::Model, quantity: i32| AnalysisEntry {
            facts: CardFacts::from(&model),
            section_id: 1,
            quantity,
            foil_quantity: 0,
        };
        let rows = [
            row(reversible(1, "Artifact", "{1}"), 2),
            row(reversible(2, "Land", ""), 3),
        ];
        let refs: Vec<&AnalysisEntry> = rows.iter().collect();
        let composed = stats::compose(&refs);
        let count = |key: &str| {
            composed
                .card_types
                .iter()
                .find(|item| item.key == key)
                .map(|item| item.count)
        };
        assert_eq!(count("Artifact"), Some(2));
        assert_eq!(count("Land"), Some(3));
        assert_eq!(count("Other"), None);
        assert_eq!(composed.land_copies, 3);
        assert_eq!(composed.mana_curve[1].count, 2);
        assert_eq!(composed.average_mana_value, Some(1.0));

        let base = analyse_mana(
            None,
            &test_fixtures::deck(
                vec![test_fixtures::section(1, "Deck", false)],
                rows.to_vec(),
            ),
        );
        assert_eq!(base.land_count, 3);
    }
}
