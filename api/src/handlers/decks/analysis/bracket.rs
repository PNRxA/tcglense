//! The deck's **estimated Commander bracket** — where a list sits on Wizards' 1–5 ladder
//! (Exhibition, Battlecruiser, Clash, High-Power, Unlimited), worked out from the cards
//! themselves. The definitions encoded here are those of [`BRACKET_RULES_SOURCE`], as of
//! [`BRACKET_RULES_AS_OF`]; both ride every estimate.
//!
//! The ladder is a conversation starter: two players compare brackets before a game so
//! neither is surprised. What makes it mechanisable is that brackets 2–4 are defined by
//! things a decklist *shows* — how many Game Changers it runs, how many of those are fast
//! mana, whether it denies lands — and bracket 5 is simply "no restrictions", so a list
//! holding something brackets 1–4 all forbid (any mass land denial, more than six Game
//! Changers, more than three of them fast mana) is bracket 5 on its cards alone. Bracket
//! 1 shares bracket 2's card restrictions and differs only in *intent*, which no card
//! text settles, so the estimate never returns it. So this module answers the half a list
//! can answer, and says plainly which half that is.
//!
//! **The estimate is a floor.** It reports the lowest bracket the deck's cards don't rule
//! out; everything it can't see — a two-card combo, an extra-turn plan, what you built the
//! deck *for* — can only move a deck up. That is the same stance [`super::rules`] takes on
//! legality (a false "in breach" is worse than a miss).
//!
//! Which Game Changers are fast mana is the one thing the catalog doesn't carry (its
//! `game_changer` flag is a plain boolean), so that category is transcribed from the same
//! announcement and counted only while the flag holds — see
//! [`super::signals::bracket::is_fast_mana_game_changer`] for what a stale list can get wrong.
//!
//! The categories it counts live in [`super::signals::bracket`], one grammar over the card's
//! own text per category (sharing its clause grammar with the deck-role predicates beside
//! it), and every matched card is handed back with the estimate — a number a player can't
//! audit is a number they won't trust. Extra turns and tutors are reported as guidance and
//! never decide the number: the extra-turn rule is about *intent* to take more than one, and
//! no bracket limits tutors any more.
//!
//! Scoped to **Commander**. The ladder is defined for that format and no other, so a deck
//! in any other format (or none) gets `None` — "nothing to say", exactly as an untracked
//! format does for legality.

use serde::Serialize;

use super::signals::bracket::{
    is_extra_turn, is_fast_mana_game_changer, is_game_changer, is_mass_land_denial, is_tutor,
};
use super::{CardFacts, DeckAnalysisInput, NameFold, fold_by_name};

/// The one format the bracket ladder is defined for, as [`super::formats`] keys it.
const BRACKET_FORMAT_KEY: &str = "commander";

/// Game Changers bracket 3 tolerates (none of them fast mana). Four to six is bracket 4.
const BRACKET_THREE_GAME_CHANGERS: i64 = 3;

/// Game Changers bracket 4 tolerates (at most three of them fast mana). Seven or more is
/// bracket 5, which has no limit.
const BRACKET_FOUR_GAME_CHANGERS: i64 = 6;

/// Fast-mana Game Changers bracket 4 tolerates; bracket 3 tolerates none. Four or more is
/// bracket 5.
const BRACKET_FOUR_FAST_MANA: i64 = 3;

/// The date of the Wizards announcement whose bracket definitions this module encodes (the
/// ladder, the verdict, the categories' descriptions and the caveats). Bumped with
/// [`BRACKET_RULES_SOURCE`] and the encoded rules whenever Wizards publishes a revision; a
/// rewording of our own descriptions or caveats with no upstream change does not bump it
/// (the procedure is `docs/operations.md` § Updating the Commander bracket rules).
pub(crate) const BRACKET_RULES_AS_OF: &str = "2026-12-14";

/// The URL of that Wizards announcement, bumped with [`BRACKET_RULES_AS_OF`] under the same
/// rule.
pub(crate) const BRACKET_RULES_SOURCE: &str = "https://magic.wizards.com/en/news/announcements/commander-brackets-beta-update-december-14-2026";

/// Cards listed per category. `count` stays exact — a deck's row count is caller-controlled
/// and this response isn't paginated, so the list is capped the way the deck list caps its
/// commanders.
const MAX_LISTED_CARDS: usize = 50;

/// Names spelled out in a reason sentence before it falls back to "and N more".
const MAX_NAMED_IN_REASON: usize = 3;

// ---------- The ladder ----------

/// One rung of the bracket ladder.
#[derive(Clone, Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct DeckBracketLevel {
    /// 1–5.
    pub bracket: i32,
    /// The bracket's name (`"Clash"`).
    pub label: String,
    /// One sentence on what playing at this bracket means.
    pub description: String,
}

/// The five brackets in order. Shipped **with every estimate** rather than mirrored
/// client-side: the panel that renders it doesn't exist until the response lands (unlike
/// the format select, which must draw without waiting on a request — see
/// `web/src/lib/legality.ts`), so a second copy would be a maintenance cost buying nothing.
const LADDER: &[(i32, &str, &str)] = &[
    (
        1,
        "Exhibition",
        "Ultra-casual. A theme, a gimmick, or a story — winning isn't the point.",
    ),
    (
        2,
        "Battlecruiser",
        "Slower games that build to big plays. No Game Changers, two-card combos or mass land denial, and no plan to take more than one extra turn.",
    ),
    (
        3,
        "Clash",
        "Up to three Game Changers, none of them fast mana. Still no two-card combos, no mass land denial, and no plan to take more than one extra turn.",
    ),
    (
        4,
        "High-Power",
        "Up to six Game Changers, at most three of them fast mana. Two-card combos and extra turns are fine; mass land denial still isn't.",
    ),
    (
        5,
        "Unlimited",
        "No restrictions at all. Includes cEDH, but isn't limited to it.",
    ),
];

fn level(bracket: i32) -> (&'static str, &'static str) {
    LADDER
        .iter()
        .find(|(number, _, _)| *number == bracket)
        .map(|(_, label, description)| (*label, *description))
        .unwrap_or(("Unknown", ""))
}

// ---------- Categories ----------

/// A category of card the bracket estimate reports. The ladder is written in terms of the
/// first four (Game Changers, the fast-mana ones among them, mass land denial, extra turns);
/// tutors are reported as information — no bracket limits them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "snake_case")]
pub enum DeckBracketSignal {
    /// On Wizards' Game Changers list (the catalog's `game_changer` flag).
    GameChanger,
    /// A Game Changer in Wizards' "Permanent Fast Mana" category — a subset of
    /// `game_changer`.
    FastMana,
    /// Destroys, bounces, or locks down everyone's lands.
    MassLandDenial,
    /// Takes (or hands out) an extra turn.
    ExtraTurn,
    /// Searches the library for something that isn't a land.
    Tutor,
}

/// The order categories are reported in: the three that decide a bracket first (fast mana
/// beside the Game Changers it is a subset of), then the two that only inform it (extra
/// turns are about intent; no bracket limits tutors).
const SIGNALS: &[(DeckBracketSignal, &str, &str)] = &[
    (
        DeckBracketSignal::GameChanger,
        "Game Changers",
        "Wizards' list of the cards that most warp a game. Brackets 1 and 2 allow none, bracket 3 up to three (none of them fast mana), bracket 4 up to six (at most three fast mana), and bracket 5 has no limit.",
    ),
    (
        DeckBracketSignal::FastMana,
        "Fast-mana Game Changers",
        "The Game Changers that Wizards lists as permanent fast mana. Bracket 3 allows none, bracket 4 up to three, and bracket 5 has no limit. Sol Ring isn't on the list.",
    ),
    (
        DeckBracketSignal::MassLandDenial,
        "Mass land denial",
        "Destroying, bouncing, or locking down everyone's lands. Only bracket 5 allows it.",
    ),
    (
        DeckBracketSignal::ExtraTurn,
        "Extra turns",
        "Brackets 1 to 3 are for decks that don't plan to take more than one extra turn — as a rule of thumb, at most one extra-turn card. Brackets 4 and 5 allow them freely.",
    ),
    (
        DeckBracketSignal::Tutor,
        "Tutors",
        "Library searches for something other than a land. No bracket limits them; a tutor on the Game Changers list counts as a Game Changer.",
    ),
];

fn matches_signal(signal: DeckBracketSignal, card: &CardFacts) -> bool {
    match signal {
        DeckBracketSignal::GameChanger => is_game_changer(card),
        DeckBracketSignal::FastMana => is_fast_mana_game_changer(card),
        DeckBracketSignal::MassLandDenial => is_mass_land_denial(card),
        DeckBracketSignal::ExtraTurn => is_extra_turn(card),
        DeckBracketSignal::Tutor => is_tutor(card),
    }
}

/// One card counted towards a category.
#[derive(Clone, Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct DeckBracketCard {
    /// External card id of one printing (for keys and links).
    pub card_id: String,
    pub name: String,
    /// Copies of that name across the deck proper (regular + foil, every section).
    pub quantity: i64,
}

/// What the deck holds in one category.
#[derive(Clone, Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct DeckBracketCategory {
    pub signal: DeckBracketSignal,
    pub label: String,
    /// What this category means for the ladder.
    pub description: String,
    /// Distinct card **names** in this category — a card held in two arts counts once.
    pub count: i64,
    /// Whether this category is what put the estimate where it is.
    pub decisive: bool,
    /// The matched cards in the deck's own order, capped (`count` stays exact).
    pub cards: Vec<DeckBracketCard>,
}

/// Everything `GET /api/decks/{game}/{deck_id}/bracket` answers.
#[derive(Clone, Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct DeckBracketEstimate {
    /// Always `"commander"` — the estimate is `None` for every other format.
    pub format_key: String,
    /// That key's display label.
    pub format_label: String,
    /// The lowest bracket the deck's cards don't rule out: 2, 3, 4 or 5. Never 1 — bracket 1
    /// shares bracket 2's card restrictions and differs only in intent, which a decklist
    /// can't settle.
    pub bracket: i32,
    /// The estimated bracket's name.
    pub label: String,
    /// One sentence on what that bracket means.
    pub description: String,
    /// All five rungs, so a client can draw the ladder without its own copy of it.
    pub ladder: Vec<DeckBracketLevel>,
    /// Why the estimate landed where it did, most decisive first.
    pub reasons: Vec<String>,
    /// What the estimate could not see. Never empty — the floor is only meaningful
    /// alongside the reasons it might be too low.
    pub caveats: Vec<String>,
    /// Every category, in a stable order, whether or not the deck holds any.
    pub categories: Vec<DeckBracketCategory>,
    /// Whether nothing in the list rules out bracket 1 — true exactly when the estimate is
    /// bracket 2, since brackets 1 and 2 share the same card restrictions. Whether the deck
    /// *is* an Exhibition deck is intent, and still the builder's call.
    pub exhibition_possible: bool,
    /// The date (`YYYY-MM-DD`) of the bracket definitions this estimate applies.
    pub rules_as_of: String,
    /// The Wizards article those bracket definitions were published in.
    pub rules_source: String,
}

// ---------- Evaluation ----------

/// "Armageddon", "Armageddon and Ravages of War", "A, B and 4 more".
///
/// `total` is the category's real count, **not** `cards.len()`: the card list is capped
/// (`MAX_LISTED_CARDS`) and the sentence states the count, so deriving the remainder from
/// the list would make a reason sentence contradict its own opening number the moment a
/// category ran past the cap.
fn name_list(cards: &[DeckBracketCard], total: i64) -> String {
    let named: Vec<&str> = cards
        .iter()
        .take(MAX_NAMED_IN_REASON)
        .map(|card| card.name.as_str())
        .collect();
    let remainder = usize::try_from(total)
        .unwrap_or(usize::MAX)
        .max(cards.len())
        .saturating_sub(named.len());
    let mut parts: Vec<String> = named.into_iter().map(str::to_string).collect();
    if remainder > 0 {
        parts.push(format!("{remainder} more"));
    }
    match parts.len() {
        0 => String::new(),
        1 => parts.remove(0),
        _ => {
            let last = parts.pop().unwrap_or_default();
            format!("{} and {last}", parts.join(", "))
        }
    }
}

fn plural(count: i64, one: &str, many: &str) -> String {
    if count == 1 {
        one.to_string()
    } else {
        many.to_string()
    }
}

/// The lowest rung each deciding category allows on its own; the estimate is the highest of
/// them. Bracket 2 is the floor a list can establish (1 is intent).
struct Rungs {
    game_changers: i32,
    fast_mana: i32,
    land_denial: i32,
}

impl Rungs {
    fn new(game_changers: i64, fast_mana: i64, land_denial: i64) -> Self {
        Self {
            game_changers: if game_changers > BRACKET_FOUR_GAME_CHANGERS {
                5
            } else if game_changers > BRACKET_THREE_GAME_CHANGERS {
                4
            } else if game_changers > 0 {
                3
            } else {
                2
            },
            // Bracket 3 allows none, so any at all is bracket 4.
            fast_mana: if fast_mana > BRACKET_FOUR_FAST_MANA {
                5
            } else if fast_mana > 0 {
                4
            } else {
                2
            },
            // Only bracket 5 allows any.
            land_denial: if land_denial > 0 { 5 } else { 2 },
        }
    }

    fn bracket(&self) -> i32 {
        self.game_changers.max(self.fast_mana).max(self.land_denial)
    }
}

/// Estimate a Commander deck's bracket from its cards.
fn estimate_bracket(format_key: &str, input: &DeckAnalysisInput) -> DeckBracketEstimate {
    // The deck **proper**: a maybeboard card is under consideration, not played, so it is
    // no more part of the bracket than it is of the card count or the legality verdict
    // (issue #570). The command zone is in — a Game Changer commander is the clearest case
    // of one there is.
    let folds = fold_by_name(&input.deck_proper());

    let mut categories: Vec<DeckBracketCategory> = SIGNALS
        .iter()
        .map(|(signal, label, description)| {
            let matched: Vec<&NameFold> = folds
                .iter()
                .filter(|fold| matches_signal(*signal, fold.facts))
                .collect();
            DeckBracketCategory {
                signal: *signal,
                label: (*label).to_string(),
                description: (*description).to_string(),
                count: matched.len() as i64,
                decisive: false,
                cards: matched
                    .iter()
                    .take(MAX_LISTED_CARDS)
                    .map(|fold| DeckBracketCard {
                        card_id: fold.card_id.clone(),
                        name: fold.facts.name.clone(),
                        quantity: fold.copies,
                    })
                    .collect(),
            }
        })
        .collect();

    let count_of = |signal: DeckBracketSignal| {
        categories
            .iter()
            .find(|category| category.signal == signal)
            .map_or(0, |category| category.count)
    };
    let game_changers = count_of(DeckBracketSignal::GameChanger);
    let fast_mana = count_of(DeckBracketSignal::FastMana);
    let land_denial = count_of(DeckBracketSignal::MassLandDenial);
    let extra_turns = count_of(DeckBracketSignal::ExtraTurn);

    let rungs = Rungs::new(game_changers, fast_mana, land_denial);
    let bracket = rungs.bracket();
    // A category put the estimate where it is when it reaches that rung on its own. Bracket 2
    // is where a list starts, so nothing decides it.
    let decides = |rung: i32| bracket > 2 && rung == bracket;

    for category in &mut categories {
        category.decisive = match category.signal {
            DeckBracketSignal::GameChanger => decides(rungs.game_changers),
            DeckBracketSignal::FastMana => decides(rungs.fast_mana),
            DeckBracketSignal::MassLandDenial => decides(rungs.land_denial),
            DeckBracketSignal::ExtraTurn | DeckBracketSignal::Tutor => false,
        };
    }
    let named = |signal: DeckBracketSignal| {
        categories
            .iter()
            .find(|category| category.signal == signal)
            .map(|category| name_list(&category.cards, category.count))
            .unwrap_or_default()
    };

    let mut reasons: Vec<String> = Vec::new();
    if land_denial > 0 {
        reasons.push(format!(
            "{land_denial} mass land denial {} — {}. Brackets 1 to 4 don't allow any.",
            plural(land_denial, "card", "cards"),
            named(DeckBracketSignal::MassLandDenial)
        ));
    }
    if decides(rungs.game_changers) {
        let limit = match rungs.game_changers {
            5 => "Bracket 4 allows at most six.",
            4 => "Bracket 3 allows at most three; bracket 4 allows up to six.",
            _ => "Brackets 1 and 2 allow none; bracket 3 allows up to three.",
        };
        reasons.push(format!(
            "{game_changers} Game {} — {}. {limit}",
            plural(game_changers, "Changer", "Changers"),
            named(DeckBracketSignal::GameChanger)
        ));
    }
    if decides(rungs.fast_mana) {
        let limit = if rungs.fast_mana == 5 {
            "Bracket 4 allows at most three."
        } else {
            "Bracket 3 allows none; bracket 4 allows up to three."
        };
        reasons.push(format!(
            "{fast_mana} fast-mana Game {} — {}. {limit}",
            plural(fast_mana, "Changer", "Changers"),
            named(DeckBracketSignal::FastMana)
        ));
    }
    // Context, not a cause: Game Changers that something else has already outranked.
    if game_changers > 0 && !decides(rungs.game_changers) {
        let changers = plural(game_changers, "Changer", "Changers");
        let names = named(DeckBracketSignal::GameChanger);
        reasons.push(if decides(rungs.fast_mana) {
            format!(
                "{game_changers} Game {changers} in all — {names}. Counted without the \
                 fast-mana limit, {} would make this bracket {}.",
                plural(game_changers, "it", "they"),
                rungs.game_changers
            )
        } else {
            // Mention the fast mana only where it, not the total, sets the bracket named.
            let fast = if rungs.fast_mana <= rungs.game_changers {
                String::new()
            } else if game_changers == 1 {
                ", which is fast mana".to_string()
            } else {
                format!(", {fast_mana} of them fast mana")
            };
            format!(
                "Also {game_changers} Game {changers}{fast} — {names}. {} would make this \
                 bracket {}.",
                plural(game_changers, "On its own it", "On their own they"),
                rungs.game_changers.max(rungs.fast_mana)
            )
        });
    }
    if reasons.is_empty() {
        reasons.push(
            "No Game Changers and no mass land denial — nothing in this list holds the deck \
             above bracket 2."
                .to_string(),
        );
    }

    // Brackets 1 and 2 share the same card restrictions, so a deck the list puts at 2 is one
    // nothing in the list keeps out of 1 — the rest is intent.
    let exhibition_possible = bracket == 2;

    let caveats = caveats(bracket, extra_turns, exhibition_possible);

    let (label, description) = level(bracket);
    DeckBracketEstimate {
        format_key: format_key.to_string(),
        format_label: super::formats::format_label(format_key),
        bracket,
        label: label.to_string(),
        description: description.to_string(),
        ladder: LADDER
            .iter()
            .map(|(bracket, label, description)| DeckBracketLevel {
                bracket: *bracket,
                label: (*label).to_string(),
                description: (*description).to_string(),
            })
            .collect(),
        reasons,
        caveats,
        categories,
        exhibition_possible,
        rules_as_of: BRACKET_RULES_AS_OF.to_string(),
        rules_source: BRACKET_RULES_SOURCE.to_string(),
    }
}

/// What the estimate could not see, at the bracket it landed on. Never empty: the floor is
/// only honest alongside the reasons it might be too low — and at bracket 5, where there is
/// nothing higher, the one caveat says that instead.
fn caveats(bracket: i32, extra_turns: i64, exhibition_possible: bool) -> Vec<String> {
    if bracket >= 5 {
        return vec![
            "Bracket 5 (Unlimited) has no restrictions, so there is nothing above this \
             estimate to rule out."
                .to_string(),
        ];
    }
    let mut caveats: Vec<String> = Vec::new();
    if bracket <= 3 {
        caveats.push(
            "Combos aren't counted here — the deck's combos read lists the ones it can \
             assemble. Brackets 1 to 3 allow no two-card combos, so a deck with one is at least \
             bracket 4."
                .to_string(),
        );
        if extra_turns > 1 {
            caveats.push(format!(
                "{extra_turns} extra-turn cards are counted. Brackets 1 to 3 are for decks that \
                 don't plan to take more than one extra turn — a rule of thumb is at most one \
                 such card — so this deck may belong in bracket 4. That's intent, which a list \
                 can't show."
            ));
        }
    }
    caveats.push(
        "The brackets are also about intent — how fast and how hard a deck means to win. A \
         list can only show the floor."
            .to_string(),
    );
    if exhibition_possible {
        caveats.push(
            "Nothing here rules out bracket 1 either — Exhibition is about how a deck was \
             built, not what it holds."
                .to_string(),
        );
    }
    caveats
}

/// Estimate a loaded deck's bracket, or `None` when its format isn't Commander — the one
/// format the ladder is defined for. `None` means "nothing to say", never "bracket 1".
pub(crate) fn analyse_bracket(
    format: Option<&str>,
    input: &DeckAnalysisInput,
) -> Option<DeckBracketEstimate> {
    let key = super::formats::normalize_format_key(format)?;
    (key == BRACKET_FORMAT_KEY).then(|| estimate_bracket(key, input))
}

#[cfg(test)]
mod tests {
    use super::super::AnalysisEntry;
    use super::*;
    use crate::handlers::decks::analysis::test_fixtures::{deck, entry, section};

    const MAIN: i32 = 1;
    const COMMAND: i32 = 2;
    const MAYBE: i32 = 3;

    fn sections() -> Vec<crate::handlers::decks::DeckSectionResponse> {
        vec![
            section(MAIN, "Main", false),
            section(COMMAND, "Commander", false),
            section(MAYBE, "Maybeboard", true),
        ]
    }

    fn category(estimate: &DeckBracketEstimate, signal: DeckBracketSignal) -> &DeckBracketCategory {
        estimate
            .categories
            .iter()
            .find(|category| category.signal == signal)
            .expect("every category is always reported")
    }

    /// A Game Changer, by index, so a test can ask for four of them without naming four
    /// real cards.
    fn game_changer(index: i32) -> AnalysisEntry {
        entry(
            &format!("gc{index}"),
            &format!("Game Changer {index}"),
            MAIN,
            1,
            0,
        )
        .game_changer(true)
    }

    /// A named card on the Game Changers list, for the fast-mana count.
    fn fast_mana(id: &str, name: &str) -> AnalysisEntry {
        entry(id, name, MAIN, 1, 0).game_changer(true)
    }

    /// The first `count` cards of a handful in Wizards' Permanent Fast Mana category.
    fn fast_mana_cards(count: usize) -> Vec<AnalysisEntry> {
        ["Ancient Tomb", "Chrome Mox", "Mana Vault", "Mox Opal"]
            .iter()
            .take(count)
            .map(|name| fast_mana(name, name))
            .collect()
    }

    fn estimate_of(entries: Vec<AnalysisEntry>) -> DeckBracketEstimate {
        analyse_bracket(Some("Commander"), &deck(sections(), entries)).unwrap()
    }

    #[test]
    fn only_commander_decks_get_an_estimate() {
        let input = deck(sections(), vec![entry("a", "A", MAIN, 1, 0)]);
        assert!(analyse_bracket(None, &input).is_none());
        assert!(analyse_bracket(Some("Modern"), &input).is_none());
        assert!(analyse_bracket(Some("Pauper Commander"), &input).is_none());
        assert!(analyse_bracket(Some("Cube"), &input).is_none());
        // Every spelling the format normaliser accepts for Commander, cEDH included — a
        // deck labelled cEDH is still estimated from its cards.
        for spelling in ["Commander", "EDH", "edh", "cedh"] {
            let estimate = analyse_bracket(Some(spelling), &input)
                .unwrap_or_else(|| panic!("{spelling} should be estimated"));
            assert_eq!(estimate.format_key, "commander");
            assert_eq!(estimate.format_label, "Commander");
        }
    }

    #[test]
    fn a_clean_list_floors_at_battlecruiser() {
        let input = deck(sections(), vec![entry("a", "Llanowar Elves", MAIN, 1, 0)]);
        let estimate = analyse_bracket(Some("Commander"), &input).unwrap();
        assert_eq!(estimate.bracket, 2);
        assert_eq!(estimate.label, "Battlecruiser");
        assert!(estimate.exhibition_possible);
        assert!(estimate.reasons[0].contains("above bracket 2"));
        assert_eq!(estimate.ladder.len(), 5, "the whole ladder ships with it");
    }

    #[test]
    fn the_ladder_is_the_current_one() {
        let input = deck(sections(), vec![entry("a", "A", MAIN, 1, 0)]);
        let estimate = analyse_bracket(Some("Commander"), &input).unwrap();
        let labels: Vec<(i32, &str)> = estimate
            .ladder
            .iter()
            .map(|rung| (rung.bracket, rung.label.as_str()))
            .collect();
        assert_eq!(
            labels,
            vec![
                (1, "Exhibition"),
                (2, "Battlecruiser"),
                (3, "Clash"),
                (4, "High-Power"),
                (5, "Unlimited"),
            ]
        );
        assert!(
            estimate
                .ladder
                .iter()
                .all(|rung| !rung.description.is_empty())
        );
    }

    /// The date and article of the definitions applied ride every estimate, so a reader can
    /// tell which revision of the brackets the number is against.
    #[test]
    fn every_estimate_carries_the_rules_it_applies() {
        let input = deck(sections(), vec![entry("a", "A", MAIN, 1, 0)]);
        let estimate = analyse_bracket(Some("Commander"), &input).unwrap();
        assert_eq!(estimate.rules_as_of, BRACKET_RULES_AS_OF);
        assert_eq!(estimate.rules_source, BRACKET_RULES_SOURCE);
        assert_eq!(estimate.rules_as_of, "2026-12-14");
        assert!(
            estimate
                .rules_source
                .starts_with("https://magic.wizards.com/")
        );
    }

    #[test]
    fn game_changers_lift_the_estimate_to_clash_then_high_power_then_unlimited() {
        let at = |count: i32| {
            let input = deck(
                sections(),
                (1..=count).map(game_changer).collect::<Vec<_>>(),
            );
            analyse_bracket(Some("Commander"), &input).unwrap()
        };

        let three = at(3);
        assert_eq!(three.bracket, 3);
        assert_eq!(three.label, "Clash");
        assert!(category(&three, DeckBracketSignal::GameChanger).decisive);
        assert!(
            !three.exhibition_possible,
            "a deck with Game Changers is not an Exhibition deck"
        );

        let four = at(4);
        assert_eq!(four.bracket, 4);
        assert_eq!(four.label, "High-Power");
        assert!(four.reasons[0].contains("at most three"));
        assert!(four.reasons[0].contains("up to six"));
        assert!(category(&four, DeckBracketSignal::GameChanger).decisive);

        let six = at(6);
        assert_eq!(six.bracket, 4, "bracket 4 allows up to six");
        assert_eq!(six.label, "High-Power");

        let seven = at(7);
        assert_eq!(seven.bracket, 5);
        assert_eq!(seven.label, "Unlimited");
        assert!(seven.reasons[0].contains("at most six"));
        assert!(category(&seven, DeckBracketSignal::GameChanger).decisive);
        assert!(!seven.exhibition_possible);
    }

    /// Bracket 3 allows no fast-mana Game Changer and bracket 4 up to three, so one lifts a
    /// deck to 4 and a fourth to 5 — with the totals alone still short of either.
    #[test]
    fn fast_mana_game_changers_lift_the_estimate_past_their_count() {
        let one = estimate_of(fast_mana_cards(1));
        assert_eq!(one.bracket, 4);
        assert!(category(&one, DeckBracketSignal::FastMana).decisive);
        assert!(!category(&one, DeckBracketSignal::GameChanger).decisive);
        assert!(!one.exhibition_possible);
        assert_eq!(
            one.reasons,
            [
                "1 fast-mana Game Changer — Ancient Tomb. Bracket 3 allows none; bracket 4 allows up to three.",
                "1 Game Changer in all — Ancient Tomb. Counted without the fast-mana limit, it would make this bracket 3.",
            ]
        );

        let three = estimate_of(fast_mana_cards(3));
        assert_eq!(three.bracket, 4, "bracket 4 allows up to three");

        let four = estimate_of(fast_mana_cards(4));
        assert_eq!(four.bracket, 5);
        assert!(category(&four, DeckBracketSignal::FastMana).decisive);
        assert!(!category(&four, DeckBracketSignal::GameChanger).decisive);
        assert_eq!(
            four.reasons,
            [
                "4 fast-mana Game Changers — Ancient Tomb, Chrome Mox, Mana Vault and 1 more. Bracket 4 allows at most three.",
                "4 Game Changers in all — Ancient Tomb, Chrome Mox, Mana Vault and 1 more. Counted without the fast-mana limit, they would make this bracket 4.",
            ]
        );
    }

    /// Fast mana is a subset: it counts as a Game Changer too, and where both limits reach the
    /// same rung both are decisive.
    #[test]
    fn fast_mana_and_the_total_can_both_decide() {
        let mut entries = fast_mana_cards(1);
        entries.extend((1..=3).map(game_changer));
        let estimate = estimate_of(entries);
        assert_eq!(estimate.bracket, 4);
        assert_eq!(category(&estimate, DeckBracketSignal::GameChanger).count, 4);
        assert_eq!(category(&estimate, DeckBracketSignal::FastMana).count, 1);
        assert!(category(&estimate, DeckBracketSignal::GameChanger).decisive);
        assert!(category(&estimate, DeckBracketSignal::FastMana).decisive);
        assert_eq!(estimate.reasons.len(), 2);
        assert!(estimate.reasons[0].starts_with("4 Game Changers — "));
        assert!(estimate.reasons[1].starts_with("1 fast-mana Game Changer — "));

        // Seven in all is bracket 5 on the total; one fast-mana card decided nothing.
        let mut entries = fast_mana_cards(1);
        entries.extend((1..=6).map(game_changer));
        let estimate = estimate_of(entries);
        assert_eq!(estimate.bracket, 5);
        assert!(!category(&estimate, DeckBracketSignal::FastMana).decisive);
        assert_eq!(estimate.reasons.len(), 1);
    }

    /// Only a flagged card on Wizards' list counts: not the name without the flag, not a Game
    /// Changer of another category, and not a card under consideration.
    #[test]
    fn what_is_not_fast_mana_does_not_lift_the_estimate() {
        let unflagged = estimate_of(vec![entry("mv", "Mana Vault", MAIN, 1, 0)]);
        assert_eq!(unflagged.bracket, 2);

        let others = estimate_of(vec![
            fast_mana("md", "Mana Drain"),
            fast_mana("jw", "Jeska's Will"),
            entry("sr", "Sol Ring", MAIN, 1, 0).game_changer(false),
        ]);
        assert_eq!(others.bracket, 3);
        assert_eq!(category(&others, DeckBracketSignal::FastMana).count, 0);
        assert!(!category(&others, DeckBracketSignal::FastMana).decisive);

        let maybe = estimate_of(vec![
            entry("mv", "Mana Vault", MAYBE, 1, 0).game_changer(true),
        ]);
        assert_eq!(maybe.bracket, 2);
        assert_eq!(category(&maybe, DeckBracketSignal::FastMana).count, 0);

        let reversible = estimate_of(vec![fast_mana("mv", "Mana Vault // Mana Vault")]);
        assert_eq!(reversible.bracket, 4);
    }

    /// Beside mass land denial fast mana is context, like the total — unless it reaches
    /// bracket 5 on its own.
    #[test]
    fn fast_mana_beside_land_denial() {
        let with_denial = |mut entries: Vec<AnalysisEntry>| {
            entries.push(entry("arm", "Armageddon", MAIN, 1, 0).oracle("Destroy all lands."));
            estimate_of(entries)
        };

        let one = with_denial(fast_mana_cards(1));
        assert_eq!(one.bracket, 5);
        assert!(!category(&one, DeckBracketSignal::FastMana).decisive);
        assert_eq!(
            one.reasons[1],
            "Also 1 Game Changer, which is fast mana — Ancient Tomb. On its own it would make this bracket 4."
        );

        let mut entries = fast_mana_cards(1);
        entries.push(game_changer(1));
        assert_eq!(
            with_denial(entries).reasons[1],
            "Also 2 Game Changers, 1 of them fast mana — Ancient Tomb and Game Changer 1. On their own they would make this bracket 4."
        );

        let four = with_denial(fast_mana_cards(4));
        assert!(category(&four, DeckBracketSignal::MassLandDenial).decisive);
        assert!(category(&four, DeckBracketSignal::FastMana).decisive);
        assert!(!category(&four, DeckBracketSignal::GameChanger).decisive);
        assert_eq!(four.reasons.len(), 3);
        assert!(four.reasons[1].starts_with("4 fast-mana Game Changers"));
    }

    /// Only bracket 5 allows mass land denial, so one such card — with no Game Changers at
    /// all — is bracket 5 on its own.
    #[test]
    fn mass_land_denial_alone_reaches_unlimited() {
        let input = deck(
            sections(),
            vec![entry("arm", "Armageddon", MAIN, 1, 0).oracle("Destroy all lands.")],
        );
        let estimate = analyse_bracket(Some("Commander"), &input).unwrap();
        assert_eq!(estimate.bracket, 5);
        assert_eq!(estimate.label, "Unlimited");
        assert_eq!(category(&estimate, DeckBracketSignal::GameChanger).count, 0);
        assert!(category(&estimate, DeckBracketSignal::MassLandDenial).decisive);
        assert!(!category(&estimate, DeckBracketSignal::GameChanger).decisive);
        assert!(estimate.reasons[0].contains("Armageddon"));
        assert!(estimate.reasons[0].contains("Brackets 1 to 4"));
    }

    /// With mass land denial present, Game Changers are context unless they'd reach bracket 5
    /// on their own — `decisive` means "this is what put the estimate where it is".
    #[test]
    fn game_changers_beside_land_denial_are_context_unless_they_reach_five() {
        let with_changers = |count: i32| {
            let mut entries =
                vec![entry("arm", "Armageddon", MAIN, 1, 0).oracle("Destroy all lands.")];
            entries.extend((1..=count).map(game_changer));
            analyse_bracket(Some("Commander"), &deck(sections(), entries)).unwrap()
        };

        let one = with_changers(1);
        assert_eq!(one.bracket, 5);
        assert!(category(&one, DeckBracketSignal::MassLandDenial).decisive);
        assert!(!category(&one, DeckBracketSignal::GameChanger).decisive);
        assert_eq!(
            one.reasons[1],
            "Also 1 Game Changer — Game Changer 1. On its own it would make this bracket 3."
        );

        let five = with_changers(5);
        assert_eq!(five.bracket, 5);
        assert!(!category(&five, DeckBracketSignal::GameChanger).decisive);
        assert!(five.reasons[1].starts_with("Also 5 Game Changers"));
        assert!(five.reasons[1].ends_with("would make this bracket 4."));

        let seven = with_changers(7);
        assert_eq!(seven.bracket, 5);
        assert!(category(&seven, DeckBracketSignal::MassLandDenial).decisive);
        assert!(category(&seven, DeckBracketSignal::GameChanger).decisive);
        assert!(seven.reasons[1].contains("Bracket 4 allows at most six."));
    }

    /// Extra turns and tutors are reported but never move the number: the extra-turn rule is
    /// about intent, and no bracket limits tutors.
    #[test]
    fn extra_turns_and_tutors_inform_without_deciding() {
        let input = deck(
            sections(),
            vec![
                entry("tw", "Time Warp", MAIN, 1, 0).oracle("Take an extra turn after this one."),
                entry("tw2", "Temporal Manipulation", MAIN, 1, 0)
                    .oracle("Take an extra turn after this one."),
                entry("dt", "Demonic Tutor", MAIN, 1, 0)
                    .oracle("Search your library for a card, then shuffle and put that card into your hand."),
            ],
        );
        let estimate = analyse_bracket(Some("Commander"), &input).unwrap();
        assert_eq!(estimate.bracket, 2, "neither category decides a bracket");
        assert_eq!(category(&estimate, DeckBracketSignal::ExtraTurn).count, 2);
        assert_eq!(category(&estimate, DeckBracketSignal::Tutor).count, 1);
        assert!(!category(&estimate, DeckBracketSignal::ExtraTurn).decisive);
        assert!(!category(&estimate, DeckBracketSignal::Tutor).decisive);
        assert!(
            estimate.exhibition_possible,
            "brackets 1 and 2 share their card restrictions, extra turns included"
        );
        assert!(
            estimate
                .caveats
                .iter()
                .any(|c| c.starts_with("2 extra-turn cards are counted")),
            "the caveat has to say what wasn't checked: {:?}",
            estimate.caveats
        );
    }

    /// One extra-turn card is within the rule of thumb, so it earns no caveat of its own.
    #[test]
    fn a_single_extra_turn_card_is_within_the_rule_of_thumb() {
        let input = deck(
            sections(),
            vec![entry("tw", "Time Warp", MAIN, 1, 0).oracle("Take an extra turn after this one.")],
        );
        let estimate = analyse_bracket(Some("Commander"), &input).unwrap();
        assert_eq!(estimate.bracket, 2);
        assert!(estimate.exhibition_possible);
        assert!(
            !estimate
                .caveats
                .iter()
                .any(|c| c.contains("extra-turn cards"))
        );
    }

    /// The command zone counts — a Game Changer commander is the clearest case of one.
    #[test]
    fn a_game_changer_commander_counts() {
        let input = deck(
            sections(),
            vec![entry("cmd", "Thrasios, Triton Hero", COMMAND, 1, 0).game_changer(true)],
        );
        let estimate = analyse_bracket(Some("Commander"), &input).unwrap();
        assert_eq!(estimate.bracket, 3);
        assert_eq!(
            category(&estimate, DeckBracketSignal::GameChanger).cards[0].name,
            "Thrasios, Triton Hero"
        );
    }

    /// A maybeboard card is being considered, not played — the same split every other
    /// "what is this deck" reader makes (issue #570).
    #[test]
    fn a_maybeboard_card_is_not_part_of_the_estimate() {
        let input = deck(
            sections(),
            vec![
                entry("arm", "Armageddon", MAYBE, 1, 0).oracle("Destroy all lands."),
                entry("gc", "Rhystic Study", MAYBE, 1, 0).game_changer(true),
            ],
        );
        let estimate = analyse_bracket(Some("Commander"), &input).unwrap();
        assert_eq!(estimate.bracket, 2);
        assert_eq!(category(&estimate, DeckBracketSignal::GameChanger).count, 0);
    }

    /// Two printings of one Game Changer are one Game Changer, with both copies counted —
    /// the same fold the legality verdict does.
    #[test]
    fn printings_of_one_name_fold_into_one_card() {
        let input = deck(
            sections(),
            vec![
                entry("a1", "Rhystic Study", MAIN, 1, 0).game_changer(true),
                entry("a2", "Rhystic Study", COMMAND, 0, 1).game_changer(true),
            ],
        );
        let estimate = analyse_bracket(Some("Commander"), &input).unwrap();
        let changers = category(&estimate, DeckBracketSignal::GameChanger);
        assert_eq!(changers.count, 1);
        assert_eq!(changers.cards.len(), 1);
        assert_eq!(changers.cards[0].quantity, 2);
    }

    /// A zero-count row is a deck entry on its way out; it is not in the deck.
    #[test]
    fn a_zero_count_row_is_not_in_the_deck() {
        let input = deck(
            sections(),
            vec![entry("gc", "Rhystic Study", MAIN, 0, 0).game_changer(true)],
        );
        let estimate = analyse_bracket(Some("Commander"), &input).unwrap();
        assert_eq!(estimate.bracket, 2);
    }

    /// `count` is exact even when the list is capped, so a huge deck can't quietly report
    /// fewer Game Changers than it holds — and the reason sentence's own arithmetic has to
    /// agree with that count rather than with the capped list it names three cards from.
    #[test]
    fn the_card_list_is_capped_but_the_count_is_not() {
        let entries: Vec<AnalysisEntry> = (1..=(MAX_LISTED_CARDS as i32 + 5))
            .map(game_changer)
            .collect();
        let input = deck(sections(), entries);
        let estimate = analyse_bracket(Some("Commander"), &input).unwrap();
        let changers = category(&estimate, DeckBracketSignal::GameChanger);
        assert_eq!(changers.count, MAX_LISTED_CARDS as i64 + 5);
        assert_eq!(changers.cards.len(), MAX_LISTED_CARDS);
        assert!(
            estimate.reasons[0].contains(&format!(
                "and {} more",
                MAX_LISTED_CARDS + 5 - MAX_NAMED_IN_REASON
            )),
            "the sentence must account for every card it counted, got: {}",
            estimate.reasons[0]
        );
    }

    /// Every category is always reported, in a stable order, so a client can lay the panel
    /// out without conditional slots.
    #[test]
    fn every_category_is_always_reported_in_order() {
        let input = deck(sections(), vec![entry("a", "A", MAIN, 1, 0)]);
        let estimate = analyse_bracket(Some("Commander"), &input).unwrap();
        let signals: Vec<DeckBracketSignal> = estimate
            .categories
            .iter()
            .map(|category| category.signal)
            .collect();
        assert_eq!(
            signals,
            vec![
                DeckBracketSignal::GameChanger,
                DeckBracketSignal::FastMana,
                DeckBracketSignal::MassLandDenial,
                DeckBracketSignal::ExtraTurn,
                DeckBracketSignal::Tutor,
            ]
        );
        assert!(
            estimate
                .categories
                .iter()
                .all(|c| !c.description.is_empty()),
            "each category explains itself"
        );
    }

    /// The floor is only honest alongside what it couldn't see, so the caveats are never
    /// empty — and which ones apply depends on the rung the estimate landed on.
    #[test]
    fn the_caveats_follow_the_bracket() {
        let combos = |c: &String| c.contains("Combos aren't counted");
        let intent = |c: &String| c.contains("also about intent");
        let exhibition = |c: &String| c.contains("rules out bracket 1");
        let tutor = |c: &String| c.to_lowercase().contains("tutor");
        let at = |entries: Vec<AnalysisEntry>| {
            analyse_bracket(Some("Commander"), &deck(sections(), entries)).unwrap()
        };

        // Bracket 2: combos, intent, Exhibition.
        let two = at(vec![entry("a", "A", MAIN, 1, 0)]);
        assert_eq!(two.bracket, 2);
        assert!(two.caveats.iter().any(combos));
        assert!(two.caveats.iter().any(intent));
        assert!(two.caveats.iter().any(exhibition));

        // Bracket 3: combos and intent.
        let three = at((1..=2).map(game_changer).collect());
        assert_eq!(three.bracket, 3);
        assert!(three.caveats.iter().any(combos));
        assert!(three.caveats.iter().any(intent));
        assert!(!three.caveats.iter().any(exhibition));

        // Bracket 4: intent — two-card combos are allowed here.
        let four = at((1..=5).map(game_changer).collect());
        assert_eq!(four.bracket, 4);
        assert!(!four.caveats.iter().any(combos));
        assert!(four.caveats.iter().any(intent));
        assert!(!four.caveats.iter().any(exhibition));

        // Bracket 5: nothing above it, and one caveat that says so.
        let five = at(vec![
            entry("arm", "Armageddon", MAIN, 1, 0).oracle("Destroy all lands."),
            game_changer(1),
        ]);
        assert_eq!(five.bracket, 5);
        assert!(category(&five, DeckBracketSignal::MassLandDenial).decisive);
        assert!(
            !category(&five, DeckBracketSignal::GameChanger).decisive,
            "one Game Changer didn't put a land-denial deck at bracket 5"
        );
        assert_eq!(five.caveats.len(), 1);
        assert!(five.caveats[0].contains("no restrictions"));

        // Fast mana is counted, so it is no longer something the estimate can't see.
        let fast = at(vec![fast_mana("mv", "Mana Vault")]);
        for estimate in [&two, &three, &four, &five, &fast] {
            assert!(
                !estimate.caveats.iter().any(|c| c.contains("fast mana")),
                "{:?}",
                estimate.caveats
            );
        }

        // No bracket restricts tutors, so no caveat anywhere mentions them.
        for estimate in [&two, &three, &four, &five] {
            assert!(!estimate.caveats.is_empty());
            assert!(
                !estimate.caveats.iter().any(tutor),
                "{:?}",
                estimate.caveats
            );
        }
    }

    #[test]
    fn a_reason_names_at_most_three_cards_then_counts_the_rest() {
        let cards: Vec<DeckBracketCard> = ["A", "B", "C", "D", "E"]
            .iter()
            .map(|name| DeckBracketCard {
                card_id: name.to_lowercase(),
                name: (*name).to_string(),
                quantity: 1,
            })
            .collect();
        assert_eq!(name_list(&cards, 5), "A, B, C and 2 more");
        assert_eq!(name_list(&cards[..1], 1), "A");
        assert_eq!(name_list(&cards[..2], 2), "A and B");
        assert_eq!(name_list(&[], 0), "");
        // The remainder counts up to the CATEGORY's total, not the capped list's length —
        // otherwise "60 Game Changers — A, B, C and 47 more" accounts for 50 of the 60 it
        // just claimed, and contradicts the count the panel shows beside it.
        assert_eq!(name_list(&cards, 60), "A, B, C and 57 more");
    }
}
