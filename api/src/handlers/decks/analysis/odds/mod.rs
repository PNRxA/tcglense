//! **Draw odds for groups of cards** (issue #763) — "two or more lands **and** a ramp piece
//! by turn three", answered exactly rather than left to arithmetic.
//!
//! The stats read answers P(at least one copy of one named card). This read takes up to
//! four **conditions combined with AND**, each a group of cards and a count (`min`, and
//! optionally `max`), where a group is a list of card names, the lands, a deckbuilding role
//! (through the roles read's own [`matches_role`]) or a section by name — and answers the
//! probability that every one holds after `cards_seen` cards, plus the whole curve over
//! 1..=30, as the stats read returns its curve.
//!
//! Three files, one concern each: [`params`] is what is asked (the query-string grammar and
//! every bound, `422` before anything loads); [`dp`] is the pure maths (a multivariate
//! hypergeometric over disjoint membership classes, checked against brute force); this file
//! resolves the groups against a loaded deck and assembles the answer.
//!
//! Rules this read keeps:
//!
//! * The **library** is the stats read's: [`default_library_section_ids`] (derived from
//!   `rules::deck_zone`, never a second list of names) or the `sections` override. The
//!   command zone is not in it by default — a commander is cast, not drawn — and the answer
//!   says so, with how many copies sit there; an override that names a command-zone section
//!   puts it in the library (as the stats read allows), and the caveat says that instead.
//! * A **role group is a floor**: the role grammar declines when unsure, so a card it left
//!   out could only have made a condition easier to meet — the true odds can only be higher.
//!   The answer carries `is_floor` and the caveat, the way the bracket carries its floor; and
//!   a role group takes no `max` (an upper bound would undo the floor).
//! * Nothing is per-copy: the library folds into at most 2⁴ classes, and the DP's state is
//!   each condition's count capped at its threshold.

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::Serialize;

use crate::error::AppError;

use super::roles::{DeckRole, matches_role};
use super::rules::{DeckZone, deck_zone, own_names};
use super::stats::{MAX_CARDS_SEEN, default_library_section_ids, parse_section_ids, type_words};
use super::{AnalysisEntry, DeckAnalysisInput};

pub(crate) mod dp;
pub(crate) mod params;

pub(crate) use params::{
    DEFAULT_CARDS_SEEN, DeckOddsCondition, MAX_CONDITION_COUNT, MAX_GROUP_NAMES,
    MAX_ODDS_CONDITIONS, MAX_ODDS_NAME_CHARS, OddsRequest, validate_conditions,
};
pub use params::{DeckOddsGroup, OddsParams};

use dp::{Bounds, joint_curve};

/// The library caveat, on every answer: where the odds are drawn from — completed by
/// [`COMMAND_ZONE_OUT_NOTE`] or [`COMMAND_ZONE_IN_NOTE`] (see [`library_note`]).
pub(crate) const LIBRARY_NOTE: &str = "Drawn from the library only — the sections shuffled \
     into it (by default everything but maybeboards, the command zone and the sideboard).";

/// The library caveat's tail when no command-zone section is in the library (the default).
pub(crate) const COMMAND_ZONE_OUT_NOTE: &str = "The command zone is not in the library: a \
     commander is cast, not drawn, so it counts towards no group.";

/// The library caveat's tail when the `sections` override named a command-zone section.
pub(crate) const COMMAND_ZONE_IN_NOTE: &str = "The `sections` override put the command zone in \
     the library, so its cards count as drawn.";

/// The library caveat for this request: whether a command-zone section is actually in it.
fn library_note(command_zone_in_library: bool) -> String {
    let tail = if command_zone_in_library {
        COMMAND_ZONE_IN_NOTE
    } else {
        COMMAND_ZONE_OUT_NOTE
    };
    format!("{LIBRARY_NOTE} {tail}")
}

/// The role caveat, on an answer with a role group.
pub(crate) const ROLE_FLOOR_NOTE: &str = "A role group is a floor: the role grammar leaves out \
     any card it is unsure of, so the true odds can only be higher.";

/// One condition as answered: what was asked, what it matched, and its own odds.
#[derive(Clone, Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct DeckOddsConditionResult {
    /// The group, as asked (a section by the name given, card names as given).
    pub group: DeckOddsGroup,
    /// A short human label for the group (`"Lands"`, `"Ramp"`, `"Section: Main"`, the names).
    pub label: String,
    /// At least this many of the group's copies seen.
    pub min: i64,
    /// At most this many, when given.
    pub max: Option<i64>,
    /// Copies of the group in the library — what the group resolved to (so "ramp" can be
    /// checked against the deck).
    pub copies: i64,
    /// This condition **alone** after `cards_seen` cards.
    pub probability: f64,
    /// For a `cards` group: the names asked for that no library card answers to — by its
    /// full name or either `//` half (a typo, or a card outside the shuffled sections).
    /// Empty otherwise.
    pub unmatched_names: Vec<String>,
    /// Whether the count is a floor (a role group) — the true odds can only be higher.
    pub is_floor: bool,
}

/// Everything `GET /api/decks/{game}/{deck_id}/odds` answers.
#[derive(Clone, Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct DeckGroupOdds {
    /// Size of the pool the odds are drawn from.
    pub library_size: i64,
    /// The section ids that made up the library for this request.
    pub library_section_ids: Vec<i32>,
    /// The section ids the library defaults to when the request names none.
    pub default_library_section_ids: Vec<i32>,
    /// Copies in command-zone sections that are not in the library — never drawn, so in no
    /// group's count.
    pub command_zone_copies: i64,
    /// How many cards the `probability` figure assumes were seen (clamped to the library).
    pub cards_seen: i64,
    /// P(every condition holds) after `cards_seen` cards.
    pub probability: f64,
    /// The whole curve: `curve[i]` is P(every condition holds) after `i + 1` cards, for
    /// 1..=min(30, library_size).
    pub curve: Vec<f64>,
    /// Each condition in the order asked, with what its group resolved to.
    pub conditions: Vec<DeckOddsConditionResult>,
    /// Whether the answer is a floor — some group is a role, whose count can only be low.
    pub is_floor: bool,
    /// What the numbers do not cover. Never empty.
    pub caveats: Vec<String>,
}

/// A condition's group, resolved against the loaded deck.
enum Resolved {
    Names(HashSet<String>),
    Lands,
    Role(DeckRole),
    Section(i32),
}

/// Find a section by name: exact, else case-insensitive when that finds exactly one.
fn find_section(input: &DeckAnalysisInput, name: &str) -> Result<i32, AppError> {
    if let Some(section) = input.sections.iter().find(|s| s.name == name) {
        return Ok(section.id);
    }
    let folded: Vec<i32> = input
        .sections
        .iter()
        .filter(|s| s.name.to_lowercase() == name.to_lowercase())
        .map(|s| s.id)
        .collect();
    match folded.as_slice() {
        [id] => Ok(*id),
        _ => {
            let names: Vec<&str> = input.sections.iter().map(|s| s.name.as_str()).collect();
            Err(AppError::Validation(format!(
                "no section named \"{name}\"{}; this deck's sections are: {}",
                if folded.len() > 1 { " (ambiguous)" } else { "" },
                if names.is_empty() {
                    "(none)".to_string()
                } else {
                    names.join(", ")
                }
            )))
        }
    }
}

fn label(input: &DeckAnalysisInput, group: &DeckOddsGroup) -> String {
    match group {
        DeckOddsGroup::Cards { names } => names.join(", "),
        DeckOddsGroup::Lands => "Lands".to_string(),
        DeckOddsGroup::Role { role } => role.label().to_string(),
        DeckOddsGroup::Section { name } => {
            // The deck's own spelling, when the name resolved case-insensitively.
            let shown = find_section(input, name)
                .ok()
                .and_then(|id| input.sections.iter().find(|s| s.id == id))
                .map_or(name.as_str(), |s| s.name.as_str());
            format!("Section: {shown}")
        }
    }
}

/// Whether one deck row counts towards a resolved group. `own` is the row's
/// [`own_names`] — its printed name and each `//` half, lowercased — so a `cards` group
/// finds "Fire // Ice" by "Fire", an MDFC by its front face, and a reversible printing
/// ("Okaun, Eye of Chaos // Okaun, Eye of Chaos") by the card's own name. A yes/no per row,
/// never a count: a group listing both "Fire" and "Fire // Ice" still holds the row once,
/// which is what keeps the membership classes below disjoint. `role_cache` memoises the
/// role grammar per card name — every printing of a name has the same rules text.
fn counts_towards(
    group: &Resolved,
    entry: &AnalysisEntry,
    own: &[String],
    role_cache: &mut HashMap<(String, DeckRole), bool>,
) -> bool {
    match group {
        Resolved::Names(names) => own.iter().any(|name| names.contains(name)),
        Resolved::Lands => type_words(entry.facts.type_line.as_deref()).contains("Land"),
        Resolved::Role(role) => *role_cache
            .entry((entry.facts.name.clone(), *role))
            .or_insert_with(|| matches_role(*role, &entry.facts)),
        Resolved::Section(id) => entry.section_id == *id,
    }
}

fn to_u32(value: i64) -> u32 {
    u32::try_from(value.max(0)).unwrap_or(u32::MAX)
}

/// Compute the group draw odds for a loaded deck. `422` for a bound out of range, a
/// malformed `sections` list, or a section group naming no section of this deck.
pub(crate) fn analyse_odds(
    input: &DeckAnalysisInput,
    request: &OddsRequest,
) -> Result<DeckGroupOdds, AppError> {
    request.validate()?;

    let default_library_section_ids = default_library_section_ids(&input.sections);
    let library_section_ids = match request.sections.as_deref() {
        Some(raw) => parse_section_ids(raw)?,
        None => default_library_section_ids.clone(),
    };
    let library = input.in_sections(&library_section_ids);

    let resolved: Vec<Resolved> = request
        .conditions
        .iter()
        .map(|condition| {
            Ok(match &condition.group {
                DeckOddsGroup::Cards { names } => {
                    Resolved::Names(names.iter().map(|n| n.trim().to_lowercase()).collect())
                }
                DeckOddsGroup::Lands => Resolved::Lands,
                DeckOddsGroup::Role { role } => Resolved::Role(*role),
                DeckOddsGroup::Section { name } => {
                    Resolved::Section(find_section(input, name.trim())?)
                }
            })
        })
        .collect::<Result<_, AppError>>()?;

    // Partition the library by membership: each copy lands in exactly one class.
    let mut role_cache = HashMap::new();
    let mut classes: BTreeMap<u32, u64> = BTreeMap::new();
    let mut group_copies = vec![0i64; resolved.len()];
    let mut library_names: HashSet<String> = HashSet::new();
    let mut library_size = 0i64;
    for entry in &library {
        let copies = entry.copies();
        if copies == 0 {
            continue;
        }
        library_size = library_size.saturating_add(copies);
        let own = own_names(&entry.facts);
        // Every name the row answers to, so `unmatched_names` agrees with what counted.
        library_names.extend(own.iter().cloned());
        let mut mask = 0u32;
        for (bit, group) in resolved.iter().enumerate() {
            if counts_towards(group, entry, &own, &mut role_cache) {
                mask |= 1 << bit;
                group_copies[bit] = group_copies[bit].saturating_add(copies);
            }
        }
        *classes.entry(mask).or_default() += copies as u64;
    }
    let classes: Vec<(u32, u64)> = classes.into_iter().collect();

    let bounds: Vec<Bounds> = request
        .conditions
        .iter()
        .map(|c| Bounds {
            min: to_u32(c.min),
            max: c.max.map(to_u32),
        })
        .collect();

    let max_seen = to_u32(library_size.min(MAX_CARDS_SEEN));
    let cards_seen = request
        .cards_seen
        .unwrap_or(DEFAULT_CARDS_SEEN)
        .clamp(1, MAX_CARDS_SEEN)
        .min(library_size);
    let library_u64 = library_size as u64;
    let joint = joint_curve(library_u64, &classes, &bounds, max_seen);
    let at = |curve: &[f64]| curve.get(cards_seen as usize).copied().unwrap_or(0.0);

    let conditions: Vec<DeckOddsConditionResult> = request
        .conditions
        .iter()
        .enumerate()
        .map(|(bit, condition)| {
            // The condition alone: the same DP, every class re-masked to this one bit.
            let alone: Vec<(u32, u64)> = classes
                .iter()
                .map(|(mask, size)| (u32::from(mask & (1 << bit) != 0), *size))
                .collect();
            let probability = at(&joint_curve(
                library_u64,
                &alone,
                &bounds[bit..=bit],
                max_seen,
            ));
            let unmatched_names = match &condition.group {
                DeckOddsGroup::Cards { names } => names
                    .iter()
                    .filter(|n| !library_names.contains(&n.trim().to_lowercase()))
                    .cloned()
                    .collect(),
                _ => Vec::new(),
            };
            DeckOddsConditionResult {
                group: condition.group.clone(),
                label: label(input, &condition.group),
                min: condition.min,
                max: condition.max,
                copies: group_copies[bit],
                probability,
                unmatched_names,
                is_floor: matches!(condition.group, DeckOddsGroup::Role { .. }),
            }
        })
        .collect();

    let command_zone_copies: i64 = input
        .sections
        .iter()
        .filter(|s| deck_zone(&s.name) == DeckZone::Command && !library_section_ids.contains(&s.id))
        .flat_map(|s| input.entries.iter().filter(move |e| e.section_id == s.id))
        .map(AnalysisEntry::copies)
        .fold(0i64, i64::saturating_add);

    let command_zone_in_library = input
        .sections
        .iter()
        .any(|s| deck_zone(&s.name) == DeckZone::Command && library_section_ids.contains(&s.id));

    let is_floor = conditions.iter().any(|c| c.is_floor);
    let mut caveats = vec![library_note(command_zone_in_library)];
    if is_floor {
        caveats.push(ROLE_FLOOR_NOTE.to_string());
    }
    for (condition, resolved) in request.conditions.iter().zip(&resolved) {
        if let (DeckOddsGroup::Section { .. }, Resolved::Section(id)) = (&condition.group, resolved)
            && !library_section_ids.contains(id)
        {
            caveats.push(format!(
                "{} is not in the library, so it contributes no cards.",
                label(input, &condition.group)
            ));
        }
    }

    Ok(DeckGroupOdds {
        library_size,
        library_section_ids,
        default_library_section_ids,
        command_zone_copies,
        cards_seen,
        probability: at(&joint),
        curve: joint.iter().skip(1).copied().collect(),
        conditions,
        is_floor,
        caveats,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::handlers::decks::analysis::stats::draw_probability;
    use crate::handlers::decks::analysis::test_fixtures::{deck, entry, section};

    const MAIN: i32 = 1;
    const COMMAND: i32 = 2;
    const SIDE: i32 = 3;
    const MAYBE: i32 = 4;

    fn sections() -> Vec<crate::handlers::decks::DeckSectionResponse> {
        vec![
            section(MAIN, "Main", false),
            section(COMMAND, "Commander", false),
            section(SIDE, "Sideboard", false),
            section(MAYBE, "Maybe", true),
        ]
    }

    fn request(raw: &str) -> OddsRequest {
        OddsParams {
            conditions: Some(raw.to_string()),
            ..OddsParams::default()
        }
        .parse()
        .unwrap()
    }

    /// A 40-card library: 14 lands, 2 Cultivates and 4 Sol Rings (ramp), 20 bears; a
    /// commander, a sideboard card and a maybeboard outside it.
    fn sample() -> DeckAnalysisInput {
        deck(
            sections(),
            vec![
                entry("f", "Forest", MAIN, 14, 0).type_line("Basic Land — Forest"),
                entry("w", "Cultivate", MAIN, 1, 1)
                    .type_line("Sorcery")
                    .oracle(
                        "Search your library for up to two basic land cards, reveal those cards, put one onto the battlefield tapped and the other into your hand, then shuffle.",
                    ),
                entry("s", "Sol Ring", MAIN, 4, 0)
                    .type_line("Artifact")
                    .oracle("{T}: Add {C}{C}."),
                entry("b", "Grizzly Bears", MAIN, 20, 0).type_line("Creature — Bear"),
                entry("c", "Tatyova", COMMAND, 1, 0).type_line("Legendary Creature"),
                entry("x", "Naturalize", SIDE, 1, 0).type_line("Instant"),
                entry("m", "Maybe Card", MAYBE, 3, 0).type_line("Land"),
            ],
        )
    }

    #[test]
    fn groups_resolve_against_the_library_only() {
        let odds = analyse_odds(&sample(), &request("2:lands;1:role:ramp")).unwrap();
        assert_eq!(odds.library_size, 40);
        assert_eq!(odds.library_section_ids, vec![MAIN]);
        assert_eq!(odds.default_library_section_ids, vec![MAIN]);
        assert_eq!(odds.command_zone_copies, 1);
        assert_eq!(
            odds.conditions[0].copies, 14,
            "the maybeboard's lands are out"
        );
        assert_eq!(odds.conditions[0].label, "Lands");
        assert_eq!(odds.conditions[1].label, "Ramp");
        assert_eq!(
            odds.conditions[1].copies, 6,
            "the Sol Rings and the Cultivates"
        );
        assert!(odds.conditions[1].is_floor && !odds.conditions[0].is_floor);
        assert!(odds.is_floor);
        assert_eq!(odds.cards_seen, 7);
        assert_eq!(odds.curve.len(), 30);
        assert_eq!(odds.probability, odds.curve[6]);
        assert!(odds.caveats[0].contains(COMMAND_ZONE_OUT_NOTE));
        assert!(
            !odds
                .caveats
                .iter()
                .any(|c| c.contains(COMMAND_ZONE_IN_NOTE))
        );
        assert!(odds.caveats.iter().any(|c| c.contains("floor")));
        // AND is no more likely than either condition alone.
        for condition in &odds.conditions {
            assert!(odds.probability <= condition.probability + 1e-12);
        }
    }

    #[test]
    fn a_single_name_group_is_the_stats_reads_number() {
        let odds = analyse_odds(&sample(), &request("1:cards:sol ring")).unwrap();
        assert_eq!(odds.conditions[0].copies, 4);
        for (index, p) in odds.curve.iter().enumerate() {
            let expected = draw_probability(40, 4, index as i64 + 1);
            assert!((p - expected).abs() < 1e-12);
        }
        assert!(!odds.is_floor);
        assert!(!odds.caveats.iter().any(|c| c.contains("floor")));
    }

    #[test]
    fn names_report_what_they_did_not_match() {
        let odds = analyse_odds(&sample(), &request("1:cards:Sol Ring|Tatyova|Sol Rnig")).unwrap();
        assert_eq!(odds.conditions[0].copies, 4);
        assert_eq!(
            odds.conditions[0].unmatched_names,
            vec!["Tatyova".to_string(), "Sol Rnig".to_string()],
            "the commander is not in the library"
        );
    }

    #[test]
    fn a_name_matches_a_card_by_any_of_its_own_names() {
        let multi = deck(
            sections(),
            vec![
                entry("fi", "Fire // Ice", MAIN, 4, 0).type_line("Instant // Instant"),
                entry("bg", "Bala Ged Recovery // Bala Ged Sanctuary", MAIN, 2, 0)
                    .type_line("Sorcery // Land"),
                entry(
                    "ok",
                    "Okaun, Eye of Chaos // Okaun, Eye of Chaos",
                    MAIN,
                    1,
                    0,
                )
                .type_line("Legendary Creature — Cyclops Berserker"),
                entry("b", "Grizzly Bears", MAIN, 33, 0).type_line("Creature — Bear"),
            ],
        );
        // Either half of a split card, its full name, in any case.
        for name in ["Fire", "ice", "Fire // Ice", "FIRE // ICE"] {
            let odds = analyse_odds(&multi, &request(&format!("1:cards:{name}"))).unwrap();
            assert_eq!(odds.conditions[0].copies, 4, "{name}");
            assert!(odds.conditions[0].unmatched_names.is_empty(), "{name}");
            assert!(odds.probability > 0.0, "{name}");
        }
        // An MDFC by its front face; a reversible printing by the card's own name.
        let odds = analyse_odds(&multi, &request("1:cards:Bala Ged Recovery")).unwrap();
        assert_eq!(odds.conditions[0].copies, 2);
        let odds = analyse_odds(&multi, &request("1:cards:Okaun, Eye of Chaos")).unwrap();
        assert_eq!(odds.conditions[0].copies, 1);
        assert!(odds.conditions[0].unmatched_names.is_empty());

        // A group naming one card twice over holds its row once: the classes stay a
        // partition, so this is exactly the four-copy single-name curve.
        let odds = analyse_odds(&multi, &request("1:cards:Fire|Fire // Ice|Ice|Okaun")).unwrap();
        assert_eq!(odds.conditions[0].copies, 4);
        assert_eq!(
            odds.conditions[0].unmatched_names,
            vec!["Okaun".to_string()]
        );
        for (index, p) in odds.curve.iter().enumerate() {
            let expected = draw_probability(40, 4, index as i64 + 1);
            assert!((p - expected).abs() < 1e-12, "{index}: {p} vs {expected}");
        }
        // A name the deck genuinely lacks is still reported.
        let odds = analyse_odds(&multi, &request("1:cards:Ice|Lightning Bolt")).unwrap();
        assert_eq!(odds.conditions[0].copies, 4);
        assert_eq!(
            odds.conditions[0].unmatched_names,
            vec!["Lightning Bolt".to_string()]
        );
    }

    #[test]
    fn sections_resolve_by_name_and_a_section_outside_the_library_is_said() {
        let odds =
            analyse_odds(&sample(), &request("1:section:main;0-0:section:sideboard")).unwrap();
        assert_eq!(odds.conditions[0].copies, 40);
        assert_eq!(odds.conditions[0].label, "Section: Main");
        assert_eq!(odds.conditions[1].copies, 0);
        assert_eq!(odds.probability, 1.0);
        assert!(
            odds.caveats
                .iter()
                .any(|c| c.contains("Section: Sideboard is not in the library"))
        );
        match analyse_odds(&sample(), &request("1:section:Lands")) {
            Err(AppError::Validation(message)) => {
                assert!(
                    message.contains("Main, Commander, Sideboard, Maybe"),
                    "{message}"
                );
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn the_sections_override_moves_the_library() {
        let mut ask = request("1:cards:Tatyova");
        ask.sections = Some(format!("{MAIN},{COMMAND}"));
        let odds = analyse_odds(&sample(), &ask).unwrap();
        assert_eq!(odds.library_size, 41);
        assert_eq!(odds.command_zone_copies, 0);
        assert_eq!(odds.conditions[0].copies, 1);
        // The caveat follows the library actually used, never the default's wording.
        assert!(odds.caveats[0].starts_with(LIBRARY_NOTE));
        assert!(odds.caveats[0].contains(COMMAND_ZONE_IN_NOTE));
        assert!(
            !odds
                .caveats
                .iter()
                .any(|c| c.contains(COMMAND_ZONE_OUT_NOTE))
        );
        ask.sections = Some("1,x".into());
        assert!(analyse_odds(&sample(), &ask).is_err());
    }

    #[test]
    fn an_empty_library_answers_without_a_curve() {
        let mut ask = request("1:lands");
        ask.sections = Some(String::new());
        let odds = analyse_odds(&sample(), &ask).unwrap();
        assert_eq!(odds.library_size, 0);
        assert_eq!(odds.cards_seen, 0);
        assert!(odds.curve.is_empty());
        assert_eq!(odds.probability, 0.0);
    }

    #[test]
    fn cards_seen_clamps_to_the_library_and_bounds_are_checked_again() {
        let small = deck(
            sections(),
            vec![entry("f", "Forest", MAIN, 5, 0).type_line("Basic Land — Forest")],
        );
        let mut ask = request("5:lands");
        ask.cards_seen = Some(20);
        let odds = analyse_odds(&small, &ask).unwrap();
        assert_eq!(odds.cards_seen, 5);
        assert_eq!(odds.curve.len(), 5);
        assert_eq!(odds.probability, 1.0);
        // A request built without `parse` (the MCP path) is still bounded here.
        ask.cards_seen = Some(31);
        assert!(analyse_odds(&small, &ask).is_err());
    }
}
