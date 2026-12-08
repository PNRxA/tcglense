//! `get_deck_analysis`: one of the deck page's analysis reads for one of the caller's decks,
//! through the REST handlers' own `owned_deck_*` cores (`handlers/decks/analysis/read.rs` —
//! each runs `load_deck` itself, so a deck that is not the caller's, another game's or
//! unknown is the same `"deck not found"` as every other deck tool).
//!
//! On REST every analysis read is the per-user **Analytics** rate class (30 a minute,
//! classified by path); `/api/mcp` is one path in the General bucket, so this tool charges
//! the stricter class itself through [`charge_user_class`] — the very bucket the REST
//! routes drain, so an assistant and the app share one budget. The charge comes after the
//! argument-shape checks (which touch nothing) and **before** `load_deck` or any analysis
//! work, so a refused call computes nothing; like REST, a call that then fails (an unknown
//! deck, a core's 422) has still spent its unit.
//!
//! The answer is one envelope, `{ deck_id, kind, <kind>: {...} }`; the per-kind compact
//! projections live in [`project`], [`cards`] and [`suggestions`].

mod cards;
mod project;
mod suggestions;

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::handlers::decks::{
    GoldfishParams, StatsParams, owned_deck_bracket, owned_deck_combos, owned_deck_goldfish,
    owned_deck_mana, owned_deck_pricing, owned_deck_roles, owned_deck_stats,
    owned_deck_suggestions_body, owned_deck_tokens,
};
use crate::ratelimit::{StricterClass, charge_user_class};

use super::{
    ToolContext, ToolFailure, check_len, input_schema, read_only, resolve_deck_id, resolve_game,
    trimmed,
};

pub const NAME: &str = "get_deck_analysis";
/// Longest `card` name, in characters (after trimming).
pub const MAX_CARD_NAME_CHARS: usize = 200;
/// `cards_seen`'s range — the stats read's own clamp (it also clamps to the library).
pub const MAX_CARDS_SEEN: i64 = 30;
/// Most mulligans a goldfish call takes: a London mulligan to a one-card hand.
pub const MAX_MULLIGANS: i64 = 6;

/// Which analysis `get_deck_analysis` runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars", inline)]
#[serde(rename_all = "lowercase")]
pub enum AnalysisKind {
    /// Composition (curve, colours, types, lands) and draw odds for one card.
    Stats,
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
}

impl AnalysisKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Stats => "stats",
            Self::Mana => "mana",
            Self::Roles => "roles",
            Self::Bracket => "bracket",
            Self::Tokens => "tokens",
            Self::Combos => "combos",
            Self::Pricing => "pricing",
            Self::Suggestions => "suggestions",
            Self::Goldfish => "goldfish",
        }
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct GetDeckAnalysisInput {
    /// The deck's `deck_id`, as returned by list_decks.
    #[schemars(range(min = 1))]
    pub deck_id: i64,
    /// Which analysis to run.
    pub kind: AnalysisKind,
    /// kind "stats" only: the exact name of the card to compute draw odds for (default: the
    /// most-copied card in the library).
    #[schemars(length(max = 200))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub card: Option<String>,
    /// kind "stats" only: how many cards seen the headline odds assume (1–30, default 7;
    /// also clamped to the library size).
    #[schemars(range(min = 1, max = 30))]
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
    #[schemars(range(min = 0, max = 6))]
    #[serde(default)]
    #[schemars(with = "i64")]
    pub mulligans: Option<i64>,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

/// The tool's answer: the deck, the kind, and that kind's result under its own key.
#[derive(Debug, Serialize)]
pub struct GetDeckAnalysisOutput {
    pub deck_id: i32,
    pub kind: AnalysisKind,
    #[serde(flatten)]
    pub result: AnalysisResult,
}

/// One result per kind, serialised under the kind's name (`"stats": {...}`).
#[derive(Debug, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum AnalysisResult {
    Stats(project::StatsOut),
    Mana(project::ManaOut),
    Roles(project::RolesOut),
    /// `null` unless the deck's format is Commander.
    Bracket(Option<project::BracketOut>),
    Tokens(cards::TokensOut),
    Combos(cards::CombosOut),
    Pricing(cards::PricingOut),
    Suggestions(suggestions::SuggestionsOut),
    Goldfish(cards::GoldfishOut),
}

pub fn tool() -> Tool {
    Tool::new(
        NAME,
        "Analyse one of the user's decks; `kind` picks the analysis. \"stats\": composition \
         (mana curve, colours, card types, lands, average mana value) and the chance of \
         drawing a card (`card`, an exact name; `cards_seen`). \"mana\": coloured pips \
         against sources per colour, judged by Frank Karsten's tables, with a verdict — read \
         its caveats. \"roles\": counts of ramp, draw, removal, wipes, counterspells, tutors, \
         recursion and protection, read off rules text (a card the grammar is unsure of is \
         left out; a card may fill several; roles are not a partition of the deck). \
         \"bracket\": the estimated Commander bracket — a floor (2, 3 or 4), not a verdict; \
         null when the deck's format is not Commander. \"tokens\": tokens and emblems the \
         cards make (no quantities). \"combos\": Commander Spellbook combos the deck can \
         assemble and those one card short; `available: false` means no combo data — \
         unknown, not \"no combos\". \"pricing\": `total_usd` is the deck's value \
         (maybeboard excluded); rows most expensive first, each with the cheapest printing \
         at the row's finish split. \"suggestions\": cards in the user's \
         collection the deck could play, ranked by EDHREC's global popularity (not synergy). \
         \"goldfish\": a simulated opening hand, random unless `seed` is given (`mulligans` \
         optional); pass the returned `seed` to deal the same hand again. `null` means \
         unknown or not applicable, never zero or none; lists are capped (`truncated`, exact \
         counts beside them). Analysis is rate limited: 30 calls a minute, shared with the \
         TCGLense app. Legality is in get_deck.",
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
    cards_seen: Option<i64>,
    seed: Option<u32>,
    mulligans: Option<u32>,
}

fn kind_inputs(input: &GetDeckAnalysisInput) -> Result<KindInputs, ToolFailure> {
    let card = trimmed(input.card.as_deref());
    let stats_only = card.is_some() || input.cards_seen.is_some();
    let goldfish_only = input.seed.is_some() || input.mulligans.is_some();
    if stats_only && input.kind != AnalysisKind::Stats {
        return Err(ToolFailure::new(format!(
            "`card` and `cards_seen` apply only to kind \"stats\", not \"{}\"",
            input.kind.as_str()
        )));
    }
    if goldfish_only && input.kind != AnalysisKind::Goldfish {
        return Err(ToolFailure::new(format!(
            "`seed` and `mulligans` apply only to kind \"goldfish\", not \"{}\"",
            input.kind.as_str()
        )));
    }
    if let Some(card) = card {
        check_len("card", card, MAX_CARD_NAME_CHARS)?;
    }
    if let Some(seen) = input.cards_seen
        && !(1..=MAX_CARDS_SEEN).contains(&seen)
    {
        return Err(ToolFailure::new(format!(
            "cards_seen must be between 1 and {MAX_CARDS_SEEN}"
        )));
    }
    let seed = input
        .seed
        .map(|seed| {
            u32::try_from(seed)
                .map_err(|_| ToolFailure::new("seed must be between 0 and 4294967295"))
        })
        .transpose()?;
    let mulligans = input
        .mulligans
        .map(|m| {
            u32::try_from(m)
                .ok()
                .filter(|m| i64::from(*m) <= MAX_MULLIGANS)
                .ok_or_else(|| {
                    ToolFailure::new(format!("mulligans must be between 0 and {MAX_MULLIGANS}"))
                })
        })
        .transpose()?;
    Ok(KindInputs {
        card: card.map(str::to_string),
        cards_seen: input.cards_seen,
        seed,
        mulligans,
    })
}

/// The message a call refused by the Analytics class gets (nothing was computed).
fn rate_limited_message(wait_secs: u64) -> String {
    format!(
        "Rate limited: deck analysis is limited to 30 calls a minute, shared with the \
         TCGLense app. Nothing was computed; wait {wait_secs} seconds before calling \
         get_deck_analysis again (other tools are unaffected)."
    )
}

pub async fn run(
    ctx: &ToolContext<'_>,
    input: GetDeckAnalysisInput,
) -> Result<GetDeckAnalysisOutput, ToolFailure> {
    // The argument-shape checks first: they read nothing, and a malformed call is the
    // caller's to fix whatever its budget.
    let game = resolve_game(input.game.as_deref())?;
    let deck_id = resolve_deck_id(input.deck_id)?;
    let inputs = kind_inputs(&input)?;

    // Then the Analytics unit, before any DB read: REST charges every request to these
    // paths, valid or not, so an unknown deck spends one here too.
    let user_id = ctx.principal.user.id;
    if let Err(wait) = charge_user_class(ctx.state, StricterClass::Analytics, user_id).await {
        return Err(ToolFailure::new(rate_limited_message(
            wait.as_secs().max(1),
        )));
    }

    let state = ctx.state;
    let result = match input.kind {
        AnalysisKind::Stats => {
            let params = StatsParams {
                sections: None,
                card: inputs.card.clone(),
                cards_seen: inputs.cards_seen,
            };
            let analytics = owned_deck_stats(state, user_id, &game, deck_id, &params).await?;
            AnalysisResult::Stats(project::stats(analytics, inputs.card.as_deref()))
        }
        AnalysisKind::Mana => AnalysisResult::Mana(project::mana(
            owned_deck_mana(state, user_id, &game, deck_id).await?,
        )),
        AnalysisKind::Roles => AnalysisResult::Roles(project::roles(
            owned_deck_roles(state, user_id, &game, deck_id).await?,
        )),
        AnalysisKind::Bracket => AnalysisResult::Bracket(
            owned_deck_bracket(state, user_id, &game, deck_id)
                .await?
                .map(project::bracket),
        ),
        AnalysisKind::Tokens => AnalysisResult::Tokens(cards::tokens(
            owned_deck_tokens(state, user_id, &game, deck_id).await?,
        )),
        AnalysisKind::Combos => AnalysisResult::Combos(cards::combos(
            owned_deck_combos(state, user_id, &game, deck_id).await?,
        )),
        AnalysisKind::Pricing => {
            let pricing = owned_deck_pricing(state, user_id, &game, deck_id).await?;
            let sections = cards::section_names(state, deck_id).await?;
            AnalysisResult::Pricing(cards::pricing(pricing, &sections))
        }
        AnalysisKind::Suggestions => {
            let body = owned_deck_suggestions_body(state, user_id, &game, deck_id).await?;
            AnalysisResult::Suggestions(suggestions::project(&body)?)
        }
        AnalysisKind::Goldfish => {
            let params = GoldfishParams {
                seed: inputs.seed,
                mulligans: inputs.mulligans,
                ..GoldfishParams::default()
            };
            AnalysisResult::Goldfish(cards::goldfish(
                owned_deck_goldfish(state, user_id, &game, deck_id, &params).await?,
            ))
        }
    };
    Ok(GetDeckAnalysisOutput {
        deck_id,
        kind: input.kind,
        result,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(kind: AnalysisKind) -> GetDeckAnalysisInput {
        GetDeckAnalysisInput {
            deck_id: 1,
            kind,
            card: None,
            cards_seen: None,
            seed: None,
            mulligans: None,
            game: None,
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
            "not \"no combos\"",
            "user's collection",
            "random unless `seed`",
            "30 calls a minute",
            "deck's value",
        ] {
            assert!(description.contains(phrase), "{phrase}");
        }
    }
}
