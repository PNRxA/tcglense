//! `get_deck_analysis`: one of the deck page's analysis reads for one of three sources —
//! one of the caller's decks (`deck_id`), a published precon (`precon`) or another user's
//! public deck (`deck_id` + `handle`) — through the cores each source's REST mirror runs
//! (the owner's `owned_deck_*`, the precon page's `precon_*_for`, the public share's
//! `public_deck_*_for`, all over the same `analyse_*` functions). [`source`] decides the
//! source and the kinds it supports, and dispatches.
//!
//! On REST the owner's analysis reads are the per-user **Analytics** rate class (classified
//! by path); `/api/mcp` is one path in the General bucket, so this tool charges the stricter
//! class itself ([`rate::ANALYSIS`]) — the very bucket the REST routes drain, so an
//! assistant and the app share one budget. **Every source is charged**, though the precon
//! and public mirrors are not Analytics on REST: there they are anonymous, CDN-cached reads
//! behind the per-IP public limiters, none of which an MCP call passes through — so the
//! fold over a whole deck per call is bounded the one way this endpoint can bound it, and
//! one rule covers the tool. The charge comes after the argument-shape checks (which touch
//! nothing) and **before** any DB read, so a refused call computes nothing; like REST, a
//! call that then fails (an unknown deck or precon, a core's 422) has still spent its unit.
//!
//! The answer is one envelope, `{ deck_id | precon, handle?, kind, <kind>: {...} }`; the
//! per-kind compact projections live in [`project`], [`cards`] and [`suggestions`].

mod cards;
mod project;
mod sections;
mod source;
mod suggestions;

/// A deck's legality verdict as `get_deck` and the `legality` kind both report it.
pub(crate) use project::legality as legality_summary;

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::error::AppError;
use crate::handlers::decks::{
    DeckOddsCondition, DeckOddsGroup, DeckRole, MAX_CARDS_SEEN, MAX_CONDITION_COUNT,
    MAX_GROUP_NAMES, MAX_ODDS_CONDITIONS, MAX_ODDS_NAME_CHARS, validate_conditions,
};
use crate::mcp::tools::decks::LegalitySummary;

use super::deck_cards::MAX_CARD_ID_CHARS;
use super::decks::MAX_SECTION_CHARS;
use super::precons::MAX_SLUG_CHARS;
use super::public_handle::MAX_HANDLE_CHARS;
use super::{
    ToolContext, ToolFailure, check_len, check_range, input_schema, rate, read_only, resolve_game,
    trimmed,
};
use source::Source;

pub const NAME: &str = "get_deck_analysis";
/// Longest `card` name, in characters (after trimming).
pub const MAX_CARD_NAME_CHARS: usize = 200;
/// Most mulligans a goldfish call takes: a London mulligan to a one-card hand.
pub const MAX_MULLIGANS: i64 = 6;
/// Largest goldfish opening hand — the REST read's own bound.
pub const MAX_OPENING: i64 = 40;
/// Most goldfish draws past the opening hand. REST allows 500; an answer lists every card
/// in the hand, so the tool stops at 100 — past a whole Commander library.
pub const MAX_DRAWS: i64 = 100;
/// Most section names a `sections` list takes — the most sections a deck can have.
pub const MAX_LIBRARY_SECTIONS: usize = crate::handlers::decks::MAX_SECTIONS_PER_DECK as usize;
/// Last pricing page a call may ask for.
pub const MAX_PRICING_PAGE: u32 = 10_000;

/// Which analysis `get_deck_analysis` runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars", inline)]
#[serde(rename_all = "lowercase")]
pub enum AnalysisKind {
    /// Composition (curve, colours, types, lands) and draw odds for one card.
    Stats,
    /// The exact chance that several conditions on groups of cards all hold (`conditions`).
    Odds,
    /// Coloured pips against sources, judged by Frank Karsten's tables.
    Mana,
    /// Ramp, draw, removal, wipes, counters, tutors, recursion, protection counts.
    Roles,
    /// The estimated Commander bracket (a floor; null unless the format is Commander).
    Bracket,
    /// The tokens and emblems the deck's cards make.
    Tokens,
    /// Commander Spellbook combos the deck can assemble or is one card short of.
    Combos,
    /// The deck's value, most expensive rows first, with the cheapest printing of each.
    Pricing,
    /// Cards in the user's collection the deck could play.
    Suggestions,
    /// A simulated opening hand (random unless `seed` is given).
    Goldfish,
    /// The verdict against the deck's format (null when the format is not tracked).
    Legality,
}

impl AnalysisKind {
    pub(super) fn as_str(self) -> &'static str {
        match self {
            Self::Stats => "stats",
            Self::Odds => "odds",
            Self::Mana => "mana",
            Self::Roles => "roles",
            Self::Bracket => "bracket",
            Self::Tokens => "tokens",
            Self::Combos => "combos",
            Self::Pricing => "pricing",
            Self::Suggestions => "suggestions",
            Self::Goldfish => "goldfish",
            Self::Legality => "legality",
        }
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct GetDeckAnalysisInput {
    /// One of the user's decks (a `deck_id` from list_decks); with `handle`, that user's
    /// public deck instead. Give `deck_id`, `deck_id` + `handle`, or `precon` — exactly one
    /// source.
    #[schemars(range(min = 1))]
    #[serde(default)]
    #[schemars(with = "i64")]
    pub deck_id: Option<i64>,
    /// With `deck_id`: the public handle (`name-1234`) of the user whose public deck to
    /// analyse. A private or unknown deck or handle is "deck not found".
    #[schemars(length(min = 1, max = MAX_HANDLE_CHARS))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub handle: Option<String>,
    /// A published precon's `slug` (from search_precons), instead of a deck.
    #[schemars(length(min = 1, max = MAX_SLUG_CHARS))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub precon: Option<String>,
    /// Which analysis to run.
    pub kind: AnalysisKind,
    /// kind "stats" only: the exact name of the card to compute draw odds for (default: the
    /// most-copied card in the library).
    #[schemars(length(max = MAX_CARD_NAME_CHARS))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub card: Option<String>,
    /// kinds "stats" and "odds": how many cards seen the headline odds assume (1–30,
    /// default 7; also clamped to the library size).
    #[schemars(range(min = 1, max = MAX_CARDS_SEEN))]
    #[serde(default)]
    #[schemars(with = "i64")]
    pub cards_seen: Option<i64>,
    /// kind "goldfish" only: the shuffle seed (0–4294967295). Omit for a random hand; the
    /// result echoes the seed so the same hand can be dealt again.
    #[schemars(range(min = 0, max = 4_294_967_295_i64))]
    #[serde(default)]
    #[schemars(with = "i64")]
    pub seed: Option<i64>,
    /// kind "goldfish" only: London mulligans taken before the hand (0–6, default 0).
    #[schemars(range(min = 0, max = MAX_MULLIGANS))]
    #[serde(default)]
    #[schemars(with = "i64")]
    pub mulligans: Option<i64>,
    /// kind "goldfish" only: after a mulligan, the `card_id`s (from the returned `hand`) to
    /// put on the bottom — at most one per mulligan, each a card in the opening hand as
    /// dealt. Repeat the call with the same `seed` and `mulligans` to bottom from that hand.
    #[schemars(length(max = MAX_MULLIGANS))]
    #[serde(default)]
    #[schemars(with = "Vec<String>")]
    pub bottom: Option<Vec<String>>,
    /// kind "goldfish" only: cards drawn past the opening hand (0–100, default 0; clamped to
    /// the library). Same `seed` + more `draws` = the same game one draw step later.
    #[schemars(range(min = 0, max = MAX_DRAWS))]
    #[serde(default)]
    #[schemars(with = "i64")]
    pub draws: Option<i64>,
    /// kind "goldfish" only: the opening hand size (0–40, default 7).
    #[schemars(range(min = 0, max = MAX_OPENING))]
    #[serde(default)]
    #[schemars(with = "i64")]
    pub opening: Option<i64>,
    /// kind "odds" only (and required there): 1–4 conditions, all of which must hold — each
    /// "at least `min` (and at most `max`) of a group seen". See [`OddsConditionInput`].
    #[schemars(length(min = 1, max = MAX_ODDS_CONDITIONS))]
    #[serde(default)]
    #[schemars(with = "Vec<OddsConditionInput>")]
    pub conditions: Option<Vec<OddsConditionInput>>,
    /// kinds "stats", "odds" and "goldfish": the names of the sections to shuffle as the library
    /// (default — omitted or empty — everything but maybeboards, the command zone and the
    /// sideboard). A precon's sections are "Command zone", "Deck" and "Sideboard". An
    /// unknown name is refused.
    #[schemars(length(max = MAX_LIBRARY_SECTIONS))]
    #[serde(default)]
    #[schemars(with = "Vec<String>")]
    pub sections: Option<Vec<String>>,
    /// kind "pricing" only: which page of rows (1-based, default 1; 50 rows a page, most
    /// expensive first). The totals are the whole deck's on every page.
    #[schemars(range(min = 1, max = MAX_PRICING_PAGE))]
    #[serde(default)]
    #[schemars(with = "u32")]
    pub page: Option<u32>,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

/// Which cards an odds condition counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars", inline)]
#[serde(rename_all = "lowercase")]
pub enum OddsGroupKind {
    /// The cards named in `names` (card names, case-insensitive; any printing). A name
    /// matches a card's full name or either half of a "//" name: "Fire" finds "Fire // Ice",
    /// a double-faced card answers to its front face.
    Cards,
    /// Every land (by type line).
    Lands,
    /// The cards filling `role`, as the "roles" kind counts them — a floor.
    Role,
    /// Every card in the section named `section`.
    Section,
}

/// One condition of kind "odds": at least `min` (and at most `max`) of the group's cards
/// among the cards seen.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct OddsConditionInput {
    /// Which cards count: "cards" (with `names`), "lands", "role" (with `role`) or "section"
    /// (with `section`).
    pub group: OddsGroupKind,
    /// group "cards" only: 1–20 card names (a full name or either half of a "//" name).
    #[schemars(length(max = MAX_GROUP_NAMES))]
    #[serde(default)]
    #[schemars(with = "Vec<String>")]
    pub names: Option<Vec<String>>,
    /// group "role" only: one of ramp, card_draw, removal, board_wipe, counterspell, tutor,
    /// recursion, protection.
    #[serde(default)]
    #[schemars(with = "String")]
    pub role: Option<String>,
    /// group "section" only: a section name, as get_deck lists them (a precon's are
    /// "Command zone", "Deck" and "Sideboard").
    #[schemars(length(max = MAX_ODDS_NAME_CHARS))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub section: Option<String>,
    /// At least this many of the group seen (0–8, default 1).
    #[schemars(range(min = 0, max = MAX_CONDITION_COUNT))]
    #[serde(default)]
    #[schemars(with = "i64")]
    pub min: Option<i64>,
    /// At most this many (min–8; omit for no upper bound). Not for a role group.
    #[schemars(range(min = 0, max = MAX_CONDITION_COUNT))]
    #[serde(default)]
    #[schemars(with = "i64")]
    pub max: Option<i64>,
}

/// The tool's answer: the source (`deck_id`, plus `handle` for a public deck, or `precon`),
/// the kind, and that kind's result under its own key.
#[derive(Debug, Serialize)]
pub struct GetDeckAnalysisOutput {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deck_id: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub handle: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub precon: Option<String>,
    pub kind: AnalysisKind,
    #[serde(flatten)]
    pub result: AnalysisResult,
}

/// One result per kind, serialised under the kind's name (`"stats": {...}`).
#[derive(Debug, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum AnalysisResult {
    Stats(project::StatsOut),
    Odds(project::GroupOddsOut),
    Mana(project::ManaOut),
    Roles(project::RolesOut),
    /// `null` unless the deck's format is Commander.
    Bracket(Option<project::BracketOut>),
    Tokens(cards::TokensOut),
    Combos(cards::CombosOut),
    Pricing(cards::PricingOut),
    Suggestions(suggestions::SuggestionsOut),
    Goldfish(cards::GoldfishOut),
    /// `null` when the format is not one legality is tracked for (never "illegal").
    Legality(Option<LegalitySummary>),
}

pub fn tool() -> Tool {
    Tool::new(
        NAME,
        format!(
            "Analyse a deck; `kind` picks the analysis. Give exactly one source: `deck_id` for \
             one of the user's decks (from list_decks; every kind), `deck_id` with `handle` \
             for that user's public deck (every kind but \"suggestions\"; a private or unknown \
             deck or handle is \"deck not found\"), or `precon` for a published precon (a slug \
             from search_precons; every kind but \"pricing\" and \"suggestions\"). A precon is \
             analysed as published, against the format its type states: its rows are single \
             finishes and every result folds by card, as in the deck a copy of it makes. \
             \"stats\": composition \
             (mana curve, colours, card types, lands, average mana value) and the chance of \
             drawing a card (`card`, an exact name; `cards_seen`) from the library — by \
             default everything but maybeboards, the command zone and the sideboard; \
             `sections` (section names, as get_deck lists them; a precon's are \"Command \
             zone\", \"Deck\" and \"Sideboard\") picks other sections, and `library_sections` \
             names the ones used. \"odds\": the exact chance (no simulation) that every one of \
             1–4 `conditions` holds after `cards_seen` cards (1–30, default 7) from the same \
             library (`sections` as for \"stats\"), with the curve up to 30 cards and each \
             condition's own chance; a condition is at least `min` (0–8, default 1) and at most \
             `max` of a group — `group` \"cards\" with `names`, \"lands\", \"role\" with \
             `role` (as the \"roles\" kind counts it) or \"section\" with `section`. Each \
             condition reports the `copies` its group matched (and a cards group its \
             `unmatched_names`); a role group is a floor — the role grammar leaves out cards it \
             is unsure of, so the true odds can only be higher (`is_floor`; a role group takes \
             no `max`); the command zone is not in the library unless `sections` names it. \
             \"legality\": the verdict \
             against the deck's format — `legal`, the offending cards by name with their \
             status and copies, deck-wide breaches (size, command zone, colour identity) and \
             `unknown_count` (cards with no legality data, not counted as issues); null when \
             the format is not one legality is tracked for, never \"illegal\" (the same shape \
             get_deck embeds). \"mana\": coloured pips \
             against sources per colour, judged by Frank Karsten's tables, with a verdict — read \
             its caveats. \"roles\": counts of ramp, draw, removal, wipes, counterspells, tutors, \
             recursion and protection, read off rules text (a card the grammar is unsure of is \
             left out; a card may fill several; roles are not a partition of the deck). \
             \"bracket\": the estimated Commander bracket — a floor (2, 3, 4 or 5), not a verdict, \
             with the date of the bracket rules it applies (`rules_as_of`); null when the \
             deck's format is not Commander. \"tokens\": tokens and emblems the \
             cards make (no quantities). \"combos\": Commander Spellbook combos the deck can \
             assemble and those one card short; `available: false` means no combo data — \
             unknown, not \"no combos\". \"pricing\": `total_usd` is the deck's value \
             (maybeboard excluded); rows most expensive first, each with the cheapest printing \
             at the row's finish split; 50 rows a page — `page` walks them (`line_count` \
             exact, `has_more`) while the totals and `swappable_count` stay the whole deck's, \
             so every row's cheapest printing is reachable (to swap them, \
             change_deck_card_printings). \"suggestions\" (the user's own decks only): cards in \
             the user's collection the deck could play, ranked by EDHREC's global popularity \
             (not synergy). \"goldfish\": a simulated opening hand, random unless `seed` is \
             given; pass the returned `seed` to deal the same hand again. A hand is a pure \
             function of its inputs, so with the same `seed`: `mulligans` (0–6) takes London \
             mulligans, then `bottom` puts up to one card per mulligan (`card_id`s from that \
             hand) on the bottom; `draws` (0–100) steps through the draw step; `opening` \
             (0–40, default 7) sets the hand size; `sections` picks the library as for \
             \"stats\". A library too large to shuffle, or a `bottom` card not in the hand, is \
             refused. `null` means \
             unknown or not applicable, never zero or none — except a combo's `mana_needed`, \
             `prerequisites` and `bracket_tag`, where `null` means none; lists are capped \
             (`truncated`, exact counts beside them). {}",
            rate::ANALYSIS.sentence()
        ),
        input_schema::<GetDeckAnalysisInput>(),
    )
    .with_title("Analyse deck")
    .with_annotations(read_only("Analyse deck"))
}

/// The kind-specific inputs, validated against the kind (an input for another kind is
/// refused rather than ignored).
#[derive(Debug, Default)]
struct KindInputs {
    card: Option<String>,
    /// The odds conditions, validated (empty for every other kind).
    conditions: Vec<DeckOddsCondition>,
    cards_seen: Option<i64>,
    seed: Option<u32>,
    mulligans: Option<u32>,
    /// Card ids to bottom, trimmed (empty = none).
    bottom: Vec<String>,
    draws: Option<u32>,
    opening: Option<u32>,
    /// Library section names, trimmed (empty = the default library).
    sections: Vec<String>,
    /// The pricing page, 1-based.
    page: u32,
}

/// A whole-number input in `0..=max`, as the core's unsigned parameter.
fn zero_to(field: &str, value: Option<i64>, max: i64) -> Result<Option<u32>, ToolFailure> {
    value
        .map(|v| {
            u32::try_from(v)
                .ok()
                .filter(|v| i64::from(*v) <= max)
                .ok_or_else(|| ToolFailure::new(format!("{field} must be between 0 and {max}")))
        })
        .transpose()
}

/// A list of names or ids, each trimmed; blanks are dropped (as an unfilled optional is),
/// and the list and each entry are bounded.
fn trimmed_list(
    field: &str,
    list: Option<&[String]>,
    max_items: usize,
    max_chars: usize,
) -> Result<Vec<String>, ToolFailure> {
    let list: Vec<String> = list
        .unwrap_or_default()
        .iter()
        .filter_map(|item| trimmed(Some(item)))
        .map(str::to_string)
        .collect();
    if list.len() > max_items {
        return Err(ToolFailure::new(format!(
            "{field} takes at most {max_items} entries"
        )));
    }
    for item in &list {
        check_len(field, item, max_chars)?;
    }
    Ok(list)
}

/// One condition input as the core's condition. Which field goes with which group is
/// checked here; every bound is the core's own [`validate_conditions`].
fn odds_condition(at: usize, input: &OddsConditionInput) -> Result<DeckOddsCondition, ToolFailure> {
    let stray = |field: &str| {
        ToolFailure::new(format!(
            "conditions[{at}]: `{field}` does not apply to group \"{}\"",
            match input.group {
                OddsGroupKind::Cards => "cards",
                OddsGroupKind::Lands => "lands",
                OddsGroupKind::Role => "role",
                OddsGroupKind::Section => "section",
            }
        ))
    };
    let names = input.names.as_deref().filter(|names| !names.is_empty());
    let role = trimmed(input.role.as_deref());
    let section = trimmed(input.section.as_deref());
    if names.is_some() && input.group != OddsGroupKind::Cards {
        return Err(stray("names"));
    }
    if role.is_some() && input.group != OddsGroupKind::Role {
        return Err(stray("role"));
    }
    if section.is_some() && input.group != OddsGroupKind::Section {
        return Err(stray("section"));
    }
    let group = match input.group {
        OddsGroupKind::Cards => DeckOddsGroup::Cards {
            names: names
                .unwrap_or_default()
                .iter()
                .filter_map(|name| trimmed(Some(name)))
                .map(str::to_string)
                .collect(),
        },
        OddsGroupKind::Lands => DeckOddsGroup::Lands,
        OddsGroupKind::Role => {
            let role = role.ok_or_else(|| {
                ToolFailure::new(format!("conditions[{at}]: group \"role\" needs `role`"))
            })?;
            DeckOddsGroup::Role {
                role: DeckRole::from_slug(role).ok_or_else(|| {
                    ToolFailure::new(format!(
                        "conditions[{at}]: unknown role \"{role}\" — one of: {}",
                        DeckRole::slugs().join(", ")
                    ))
                })?,
            }
        }
        OddsGroupKind::Section => DeckOddsGroup::Section {
            name: section
                .ok_or_else(|| {
                    ToolFailure::new(format!(
                        "conditions[{at}]: group \"section\" needs `section`"
                    ))
                })?
                .to_string(),
        },
    };
    Ok(DeckOddsCondition {
        group,
        min: input.min.unwrap_or(1),
        max: input.max,
    })
}

/// The `conditions` input as the core's conditions, every bound checked — before the rate
/// charge, so a malformed call spends nothing.
fn odds_conditions(list: &[OddsConditionInput]) -> Result<Vec<DeckOddsCondition>, ToolFailure> {
    if list.len() > MAX_ODDS_CONDITIONS {
        return Err(ToolFailure::new(format!(
            "conditions takes at most {MAX_ODDS_CONDITIONS} entries"
        )));
    }
    let conditions = list
        .iter()
        .enumerate()
        .map(|(index, input)| odds_condition(index, input))
        .collect::<Result<Vec<_>, _>>()?;
    validate_conditions(&conditions).map_err(|error| match error {
        AppError::Validation(message) => ToolFailure::new(format!("conditions: {message}")),
        other => ToolFailure::from(other),
    })?;
    Ok(conditions)
}

fn kind_inputs(input: &GetDeckAnalysisInput) -> Result<KindInputs, ToolFailure> {
    let kind = input.kind;
    let card = trimmed(input.card.as_deref());
    let bottom = trimmed_list(
        "bottom",
        input.bottom.as_deref(),
        MAX_MULLIGANS as usize,
        MAX_CARD_ID_CHARS,
    )?;
    let sections = trimmed_list(
        "sections",
        input.sections.as_deref(),
        MAX_LIBRARY_SECTIONS,
        MAX_SECTION_CHARS,
    )?;
    let stats_only = card.is_some();
    let goldfish_only = input.seed.is_some()
        || input.mulligans.is_some()
        || !bottom.is_empty()
        || input.draws.is_some()
        || input.opening.is_some();
    if stats_only && kind != AnalysisKind::Stats {
        return Err(ToolFailure::new(format!(
            "`card` applies only to kind \"stats\", not \"{}\"",
            kind.as_str()
        )));
    }
    if input.cards_seen.is_some() && !matches!(kind, AnalysisKind::Stats | AnalysisKind::Odds) {
        return Err(ToolFailure::new(format!(
            "`cards_seen` applies only to kinds \"stats\" and \"odds\", not \"{}\"",
            kind.as_str()
        )));
    }
    let has_conditions = input
        .conditions
        .as_ref()
        .is_some_and(|list| !list.is_empty());
    if has_conditions && kind != AnalysisKind::Odds {
        return Err(ToolFailure::new(format!(
            "`conditions` applies only to kind \"odds\", not \"{}\"",
            kind.as_str()
        )));
    }
    let conditions = if kind == AnalysisKind::Odds {
        if !has_conditions {
            return Err(ToolFailure::new(
                "kind \"odds\" needs `conditions`: 1–4 groups, e.g. [{\"group\": \"lands\",                  \"min\": 2}, {\"group\": \"role\", \"role\": \"ramp\"}]",
            ));
        }
        odds_conditions(input.conditions.as_deref().unwrap_or_default())?
    } else {
        Vec::new()
    };
    if goldfish_only && kind != AnalysisKind::Goldfish {
        return Err(ToolFailure::new(format!(
            "`seed`, `mulligans`, `bottom`, `draws` and `opening` apply only to kind \
             \"goldfish\", not \"{}\"",
            kind.as_str()
        )));
    }
    if !sections.is_empty()
        && !matches!(
            kind,
            AnalysisKind::Stats | AnalysisKind::Odds | AnalysisKind::Goldfish
        )
    {
        return Err(ToolFailure::new(format!(
            "`sections` applies only to kinds \"stats\", \"odds\" and \"goldfish\", not \"{}\"",
            kind.as_str()
        )));
    }
    if input.page.is_some() && kind != AnalysisKind::Pricing {
        return Err(ToolFailure::new(format!(
            "`page` applies only to kind \"pricing\", not \"{}\"",
            kind.as_str()
        )));
    }
    if let Some(card) = card {
        check_len("card", card, MAX_CARD_NAME_CHARS)?;
    }
    if let Some(seen) = input.cards_seen {
        check_range("cards_seen", seen, MAX_CARDS_SEEN)?;
    }
    let page = check_range("page", input.page.unwrap_or(1), MAX_PRICING_PAGE)?;
    let seed = input
        .seed
        .map(|seed| {
            u32::try_from(seed)
                .map_err(|_| ToolFailure::new("seed must be between 0 and 4294967295"))
        })
        .transpose()?;
    let mulligans = zero_to("mulligans", input.mulligans, MAX_MULLIGANS)?;
    let draws = zero_to("draws", input.draws, MAX_DRAWS)?;
    let opening = zero_to("opening", input.opening, MAX_OPENING)?;
    // One card to the bottom per mulligan (London) — the core's rule, restated here so the
    // mistake is refused before the rate charge.
    let allowed = mulligans.unwrap_or(0) as usize;
    if bottom.len() > allowed {
        return Err(ToolFailure::new(format!(
            "bottom names {} card(s), but one card goes to the bottom per mulligan and \
             mulligans is {allowed}",
            bottom.len()
        )));
    }
    // The core takes the ids comma-separated: a comma inside one would split it.
    if bottom.iter().any(|id| id.contains(',')) {
        return Err(ToolFailure::new(
            "bottom takes card_ids from the hand, and a card_id never contains a comma",
        ));
    }
    Ok(KindInputs {
        card: card.map(str::to_string),
        conditions,
        cards_seen: input.cards_seen,
        seed,
        mulligans,
        bottom,
        draws,
        opening,
        sections,
        page,
    })
}

pub async fn run(
    ctx: &ToolContext<'_>,
    input: GetDeckAnalysisInput,
) -> Result<GetDeckAnalysisOutput, ToolFailure> {
    // The argument-shape checks first: they read nothing, and a malformed call is the
    // caller's to fix whatever its budget — the source, whether it has this kind, and the
    // kind's own inputs.
    let game = resolve_game(input.game.as_deref())?;
    let source = source::source(&input)?;
    source.check_kind(input.kind)?;
    let inputs = kind_inputs(&input)?;

    // Then the Analytics unit, before any DB read, for every source: REST charges every
    // request to the owner's paths, valid or not, so an unknown deck spends one here too.
    rate::ANALYSIS.charge(ctx, NAME).await?;

    let kind = input.kind;
    let (deck_id, handle, precon, result) = match source {
        Source::Own(deck_id) => {
            let result = source::own(ctx, &game, deck_id, kind, &inputs).await?;
            (Some(deck_id), None, None, result)
        }
        Source::Precon(slug) => {
            let result = source::precon(ctx, &game, slug, kind, &inputs).await?;
            (None, None, Some(slug.to_string()), result)
        }
        Source::Public { handle, deck_id } => {
            let result = source::public(ctx, &game, handle, deck_id, kind, &inputs).await?;
            (Some(deck_id), Some(handle.to_string()), None, result)
        }
    };
    Ok(GetDeckAnalysisOutput {
        deck_id,
        handle,
        precon,
        kind,
        result,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(kind: AnalysisKind) -> GetDeckAnalysisInput {
        GetDeckAnalysisInput {
            deck_id: Some(1),
            handle: None,
            precon: None,
            kind,
            card: None,
            cards_seen: None,
            seed: None,
            mulligans: None,
            bottom: None,
            draws: None,
            opening: None,
            sections: None,
            conditions: None,
            page: None,
            game: None,
        }
    }

    fn strings(list: &[&str]) -> Option<Vec<String>> {
        Some(list.iter().map(|s| (*s).to_string()).collect())
    }

    #[test]
    fn the_goldfish_inputs_belong_to_goldfish() {
        let mut goldfish = input(AnalysisKind::Goldfish);
        goldfish.seed = Some(9);
        goldfish.mulligans = Some(2);
        goldfish.bottom = strings(&[" a ", "", "b"]);
        goldfish.draws = Some(3);
        goldfish.opening = Some(8);
        goldfish.sections = strings(&["Mainboard", "  "]);
        let inputs = kind_inputs(&goldfish).expect("valid");
        assert_eq!(inputs.bottom, ["a", "b"]);
        assert_eq!((inputs.draws, inputs.opening), (Some(3), Some(8)));
        assert_eq!(inputs.sections, ["Mainboard"]);

        for set in [
            |i: &mut GetDeckAnalysisInput| i.bottom = Some(vec!["x".into()]),
            |i: &mut GetDeckAnalysisInput| i.draws = Some(1),
            |i: &mut GetDeckAnalysisInput| i.opening = Some(7),
        ] {
            let mut stats = input(AnalysisKind::Stats);
            set(&mut stats);
            let message = kind_inputs(&stats).unwrap_err().0;
            assert!(message.contains("only to kind \"goldfish\""), "{message}");
        }
        // Blank-only lists count as absent, as for every optional.
        let mut blank = input(AnalysisKind::Roles);
        blank.bottom = strings(&[" "]);
        blank.sections = Some(Vec::new());
        assert!(kind_inputs(&blank).is_ok());
    }

    #[test]
    fn sections_are_for_stats_and_goldfish() {
        let mut stats = input(AnalysisKind::Stats);
        stats.sections = strings(&[" Deck "]);
        assert_eq!(kind_inputs(&stats).unwrap().sections, ["Deck"]);
        let mut mana = input(AnalysisKind::Mana);
        mana.sections = strings(&["Deck"]);
        let message = kind_inputs(&mana).unwrap_err().0;
        assert!(
            message.contains("\"stats\", \"odds\" and \"goldfish\""),
            "{message}"
        );
        let mut many = input(AnalysisKind::Stats);
        many.sections = Some(vec!["s".to_string(); MAX_LIBRARY_SECTIONS + 1]);
        assert!(kind_inputs(&many).unwrap_err().0.contains("at most"));
        let mut long = input(AnalysisKind::Stats);
        long.sections = Some(vec!["x".repeat(MAX_SECTION_CHARS + 1)]);
        assert!(kind_inputs(&long).unwrap_err().0.contains("sections"));
    }

    fn condition(group: OddsGroupKind) -> OddsConditionInput {
        OddsConditionInput {
            group,
            names: None,
            role: None,
            section: None,
            min: None,
            max: None,
        }
    }

    #[test]
    fn conditions_belong_to_odds_and_are_required_there() {
        let mut odds = input(AnalysisKind::Odds);
        let message = kind_inputs(&odds).unwrap_err().0;
        assert!(message.contains("needs `conditions`"), "{message}");
        odds.conditions = Some(Vec::new());
        assert!(
            kind_inputs(&odds).is_err(),
            "an empty list is no conditions"
        );

        let lands = OddsConditionInput {
            min: Some(2),
            ..condition(OddsGroupKind::Lands)
        };
        let ramp = OddsConditionInput {
            role: Some(" ramp ".into()),
            ..condition(OddsGroupKind::Role)
        };
        odds.conditions = Some(vec![lands, ramp]);
        odds.cards_seen = Some(9);
        odds.sections = strings(&["Main"]);
        let inputs = kind_inputs(&odds).expect("valid");
        assert_eq!(inputs.conditions.len(), 2);
        assert_eq!(inputs.conditions[0].min, 2);
        assert_eq!(inputs.conditions[1].min, 1, "min defaults to 1");
        assert_eq!(
            inputs.conditions[1].group,
            DeckOddsGroup::Role {
                role: DeckRole::Ramp
            }
        );
        assert_eq!(inputs.cards_seen, Some(9));

        // Under every other kind, `conditions` is refused rather than ignored.
        for kind in [
            AnalysisKind::Stats,
            AnalysisKind::Legality,
            AnalysisKind::Mana,
            AnalysisKind::Roles,
            AnalysisKind::Bracket,
            AnalysisKind::Tokens,
            AnalysisKind::Combos,
            AnalysisKind::Pricing,
            AnalysisKind::Suggestions,
            AnalysisKind::Goldfish,
        ] {
            let mut other = input(kind);
            other.conditions = Some(vec![condition(OddsGroupKind::Lands)]);
            let message = kind_inputs(&other).unwrap_err().0;
            assert!(
                message.contains("only to kind \"odds\""),
                "{kind:?}: {message}"
            );
        }
        // …and `card` stays stats-only.
        let mut odds_card = input(AnalysisKind::Odds);
        odds_card.conditions = Some(vec![condition(OddsGroupKind::Lands)]);
        odds_card.card = Some("Bolt".into());
        assert!(kind_inputs(&odds_card).unwrap_err().0.contains("`card`"));
    }

    #[test]
    fn odds_conditions_are_checked_before_the_charge() {
        let check = |conditions: Vec<OddsConditionInput>| {
            let mut odds = input(AnalysisKind::Odds);
            odds.conditions = Some(conditions);
            kind_inputs(&odds).map(|_| ()).map_err(|e| e.0)
        };
        let too_many = (0..=MAX_ODDS_CONDITIONS)
            .map(|_| condition(OddsGroupKind::Lands))
            .collect();
        assert!(check(too_many).unwrap_err().contains("at most 4"));
        let stray = OddsConditionInput {
            names: Some(vec!["Sol Ring".into()]),
            ..condition(OddsGroupKind::Lands)
        };
        assert!(
            check(vec![stray])
                .unwrap_err()
                .contains("`names` does not apply")
        );
        assert!(
            check(vec![condition(OddsGroupKind::Role)])
                .unwrap_err()
                .contains("needs `role`")
        );
        let unknown = OddsConditionInput {
            role: Some("mana".into()),
            ..condition(OddsGroupKind::Role)
        };
        assert!(
            check(vec![unknown])
                .unwrap_err()
                .contains("ramp, card_draw")
        );
        assert!(
            check(vec![condition(OddsGroupKind::Section)])
                .unwrap_err()
                .contains("needs `section`")
        );
        assert!(
            check(vec![condition(OddsGroupKind::Cards)])
                .unwrap_err()
                .contains("name at least one card")
        );
        let capped_role = OddsConditionInput {
            role: Some("ramp".into()),
            max: Some(2),
            ..condition(OddsGroupKind::Role)
        };
        assert!(check(vec![capped_role]).unwrap_err().contains("no max"));
        let too_high = OddsConditionInput {
            min: Some(MAX_CONDITION_COUNT + 1),
            ..condition(OddsGroupKind::Lands)
        };
        assert!(check(vec![too_high]).unwrap_err().contains("min"));
        let inverted = OddsConditionInput {
            min: Some(3),
            max: Some(2),
            ..condition(OddsGroupKind::Lands)
        };
        assert!(check(vec![inverted]).unwrap_err().contains("max"));
        let names = OddsConditionInput {
            names: Some(vec!["Card".to_string(); MAX_GROUP_NAMES + 1]),
            ..condition(OddsGroupKind::Cards)
        };
        assert!(check(vec![names]).unwrap_err().contains("at most 20"));
    }

    #[test]
    fn page_is_for_pricing() {
        let mut pricing = input(AnalysisKind::Pricing);
        assert_eq!(kind_inputs(&pricing).unwrap().page, 1);
        pricing.page = Some(3);
        assert_eq!(kind_inputs(&pricing).unwrap().page, 3);
        for bad in [0, MAX_PRICING_PAGE + 1] {
            pricing.page = Some(bad);
            assert!(
                kind_inputs(&pricing).unwrap_err().0.contains("page"),
                "{bad}"
            );
        }
        let mut tokens = input(AnalysisKind::Tokens);
        tokens.page = Some(2);
        let message = kind_inputs(&tokens).unwrap_err().0;
        assert!(message.contains("only to kind \"pricing\""), "{message}");
    }

    #[test]
    fn bottom_is_one_card_per_mulligan() {
        let mut goldfish = input(AnalysisKind::Goldfish);
        goldfish.bottom = strings(&["a"]);
        let message = kind_inputs(&goldfish).unwrap_err().0;
        assert!(message.contains("mulligans is 0"), "{message}");
        goldfish.mulligans = Some(1);
        assert!(kind_inputs(&goldfish).is_ok());
        goldfish.bottom = strings(&["a", "b"]);
        assert!(kind_inputs(&goldfish).is_err());
        goldfish.mulligans = Some(6);
        goldfish.bottom = Some(vec!["a".to_string(); 7]);
        assert!(kind_inputs(&goldfish).unwrap_err().0.contains("at most 6"));
        goldfish.bottom = strings(&["a,b"]);
        assert!(kind_inputs(&goldfish).unwrap_err().0.contains("comma"));
        goldfish.bottom = Some(vec!["x".repeat(MAX_CARD_ID_CHARS + 1)]);
        assert!(kind_inputs(&goldfish).unwrap_err().0.contains("bottom"));
    }

    #[test]
    fn draws_and_opening_are_range_checked() {
        for (value, ok) in [
            (0, true),
            (MAX_DRAWS, true),
            (MAX_DRAWS + 1, false),
            (-1, false),
        ] {
            let mut goldfish = input(AnalysisKind::Goldfish);
            goldfish.draws = Some(value);
            assert_eq!(kind_inputs(&goldfish).is_ok(), ok, "draws {value}");
        }
        for (value, ok) in [
            (0, true),
            (MAX_OPENING, true),
            (MAX_OPENING + 1, false),
            (-1, false),
        ] {
            let mut goldfish = input(AnalysisKind::Goldfish);
            goldfish.opening = Some(value);
            assert_eq!(kind_inputs(&goldfish).is_ok(), ok, "opening {value}");
        }
    }

    #[test]
    fn kind_inputs_belong_to_their_kind() {
        let mut stats = input(AnalysisKind::Stats);
        stats.card = Some("  Bolt ".into());
        stats.cards_seen = Some(10);
        let inputs = kind_inputs(&stats).expect("valid");
        assert_eq!(inputs.card.as_deref(), Some("Bolt"));
        assert_eq!(inputs.cards_seen, Some(10));

        let mut mana = input(AnalysisKind::Mana);
        mana.seed = Some(3);
        assert!(kind_inputs(&mana).unwrap_err().0.contains("goldfish"));
        let mut goldfish = input(AnalysisKind::Goldfish);
        goldfish.cards_seen = Some(3);
        assert!(kind_inputs(&goldfish).unwrap_err().0.contains("stats"));
        // A blank card name counts as absent, like every optional string.
        let mut blank = input(AnalysisKind::Roles);
        blank.card = Some("   ".into());
        assert!(kind_inputs(&blank).is_ok());
    }

    #[test]
    fn numeric_inputs_are_range_checked() {
        for bad in [0, 31, -1] {
            let mut stats = input(AnalysisKind::Stats);
            stats.cards_seen = Some(bad);
            assert!(kind_inputs(&stats).is_err(), "{bad}");
        }
        for (seed, ok) in [(0, true), (i64::from(u32::MAX), true), (-1, false)] {
            let mut goldfish = input(AnalysisKind::Goldfish);
            goldfish.seed = Some(seed);
            assert_eq!(kind_inputs(&goldfish).is_ok(), ok, "{seed}");
        }
        let mut too_big = input(AnalysisKind::Goldfish);
        too_big.seed = Some(i64::from(u32::MAX) + 1);
        assert!(kind_inputs(&too_big).is_err());
        for (mulligans, ok) in [(0, true), (6, true), (7, false), (-1, false)] {
            let mut goldfish = input(AnalysisKind::Goldfish);
            goldfish.mulligans = Some(mulligans);
            assert_eq!(kind_inputs(&goldfish).is_ok(), ok, "{mulligans}");
        }
        let mut long = input(AnalysisKind::Stats);
        long.card = Some("x".repeat(MAX_CARD_NAME_CHARS + 1));
        assert!(kind_inputs(&long).is_err());
    }

    #[test]
    fn the_description_states_the_caveats_and_the_rate_limit() {
        let tool = tool();
        let description = tool.description.as_deref().unwrap_or_default();
        for phrase in [
            "a floor",
            "a role group is a floor",
            "the true odds can only be higher",
            "the command zone is not in the library unless `sections` names it",
            "`conditions`",
            "not \"no combos\"",
            "user's collection",
            "random unless `seed`",
            "30 calls a minute",
            // The inputs beyond the first ones, and how they combine.
            "`bottom` puts up to one card per mulligan",
            "`draws` (0–100)",
            "`opening` (0–40, default 7)",
            "`sections` picks the library as for",
            "`page` walks them",
            "`swappable_count` stay the whole deck's",
            "deck's value",
            // The three sources, the kinds each lacks, and the new kind's null.
            "`deck_id` with `handle`",
            "every kind but \"suggestions\"",
            "every kind but \"pricing\" and \"suggestions\"",
            "rows are single finishes and every result folds by card",
            "never \"illegal\"",
            "the same shape get_deck embeds",
            "except a combo's `mana_needed`, `prerequisites` and `bracket_tag`, where `null` \
             means none",
        ] {
            assert!(description.contains(phrase), "{phrase}");
        }
    }
}
