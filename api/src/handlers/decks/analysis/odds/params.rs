//! What the odds read is asked: the conditions, their bounds, and the compact query-string
//! grammar REST spells them in. Parsing and validation only — no deck is read here, so a
//! malformed or out-of-bounds request is a `422` before anything is loaded or computed, and
//! the MCP tool runs the very same [`validate_conditions`] before it charges its rate unit.
//!
//! ## The grammar
//!
//! `?conditions=` holds up to [`MAX_ODDS_CONDITIONS`] conditions separated by `;`. Each is
//! `<count>:<group>`:
//!
//! * `<count>` is `min` ("at least min") or `min-max` ("between min and max", inclusive).
//! * `<group>` is one of `lands`, `role:<role>` (`ramp`, `card_draw`, `removal`, …),
//!   `section:<section name>` or `cards:<name>|<name>|…` (card names, matched
//!   case-insensitively against a card's full name or either `//` half).
//!
//! The count comes first so a card or section name — the only free text — is the tail, and
//! may itself contain `:` (`Circle of Protection: Red`) or `-`. A `;`, `|` or `\` inside a
//! name is written `\;`, `\|`, `\\`. `2:lands;1:role:ramp` is "two or more lands **and** a
//! ramp piece"; `1-2:cards:Sol Ring|Arcane Signet` is "one or two of those two cards".
//!
//! A single `conditions` value rather than repeated keys because the query extractor
//! (`serde_urlencoded`) does not collect repeated keys into a list — the same reason
//! `sections` and the goldfish's `bottom` are comma-joined.

use serde::{Deserialize, Serialize};

use crate::error::AppError;

use super::super::roles::DeckRole;
use super::super::stats::MAX_CARDS_SEEN;

/// Most conditions one odds request combines. Each adds a dimension to the DP's state, so
/// this — with [`MAX_CONDITION_COUNT`] — is what keeps the computation small.
pub(crate) const MAX_ODDS_CONDITIONS: usize = 4;
/// Most card names one `cards` group lists.
pub(crate) const MAX_GROUP_NAMES: usize = 20;
/// Largest `min` or `max` a condition takes. "Seven lands in my first ten cards" is a real
/// question; "nine of anything" is not one worth a bigger state — the DP's state is the
/// product of each condition's cap (at most `MAX + 2` values each), so this bounds the
/// worst case (four conditions, every one with a max, every overlap present) to ~10⁴ states,
/// tens of milliseconds.
pub(crate) const MAX_CONDITION_COUNT: i64 = 8;
/// Longest card or section name a group takes, in characters (after trimming).
pub(crate) const MAX_ODDS_NAME_CHARS: usize = 200;
/// Longest raw `conditions` value, in bytes — a bound on parsing, comfortably above
/// four groups of twenty long names.
const MAX_CONDITIONS_BYTES: usize = 20_000;
/// The headline depth when the request names none: an opening hand.
pub(crate) const DEFAULT_CARDS_SEEN: i64 = 7;

/// The cards a condition counts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DeckOddsGroup {
    /// Any of these card names (case-insensitive), every printing. A name matches a card's
    /// full name or either half of a `//` name — a split card's half, a double-faced card's
    /// face, the card a reversible `Name // Name` printing repeats.
    Cards { names: Vec<String> },
    /// Every land — the type-line test the composition's land count uses.
    Lands,
    /// The cards the roles read files under this role. A **floor**: the role grammar leaves
    /// out a card it is unsure of.
    Role { role: DeckRole },
    /// Every card in the section with this name (exact, else case-insensitive).
    Section { name: String },
}

/// One condition: at least `min`, and at most `max` when given, of the group's copies seen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DeckOddsCondition {
    pub group: DeckOddsGroup,
    pub min: i64,
    pub max: Option<i64>,
}

/// Query string of the odds read.
#[derive(Debug, Default, Deserialize, utoipa::IntoParams)]
pub struct OddsParams {
    /// The conditions, combined with AND: `<min>[-<max>]:<group>` joined by `;`, where a group
    /// is `lands`, `role:<role>`, `section:<name>` or `cards:<name>|<name>…`. At most 4
    /// conditions, 20 names a group, `min`/`max` at most 8. Escape `;`, `|` and `\` in a name
    /// with `\`. Example: `2:lands;1:role:ramp`.
    pub conditions: Option<String>,
    /// Comma-separated section ids to use as the shuffled library. Omit for the default
    /// selection; pass empty (`?sections=`) for none.
    pub sections: Option<String>,
    /// How many cards the headline probability assumes were seen (1–30, default 7; also
    /// clamped to the library size).
    pub cards_seen: Option<i64>,
}

/// A parsed, validated odds request — what every source's core takes, from REST or MCP.
#[derive(Clone, Debug, Default)]
pub(crate) struct OddsRequest {
    pub conditions: Vec<DeckOddsCondition>,
    /// The library override, comma-separated section ids (`None` = the default library).
    pub sections: Option<String>,
    pub cards_seen: Option<i64>,
}

impl OddsParams {
    /// Parse and validate the query string. `422` for a malformed condition, a bound out of
    /// range, or a `cards_seen` outside `1..=30`.
    pub(crate) fn parse(&self) -> Result<OddsRequest, AppError> {
        let conditions = parse_conditions(self.conditions.as_deref().unwrap_or_default())?;
        let request = OddsRequest {
            conditions,
            sections: self.sections.clone(),
            cards_seen: self.cards_seen,
        };
        request.validate()?;
        Ok(request)
    }
}

impl OddsRequest {
    /// Every bound the read enforces — the conditions' and `cards_seen`'s.
    pub(crate) fn validate(&self) -> Result<(), AppError> {
        validate_conditions(&self.conditions)?;
        validate_cards_seen(self.cards_seen)
    }
}

fn invalid(message: impl Into<String>) -> AppError {
    AppError::Validation(message.into())
}

/// `cards_seen`, when given, within `1..=30` — refused rather than clamped, unlike the stats
/// read's, because here it is part of a question the caller spelled out.
pub(crate) fn validate_cards_seen(cards_seen: Option<i64>) -> Result<(), AppError> {
    match cards_seen {
        Some(seen) if !(1..=MAX_CARDS_SEEN).contains(&seen) => Err(invalid(format!(
            "cards_seen must be between 1 and {MAX_CARDS_SEEN}"
        ))),
        _ => Ok(()),
    }
}

/// The bounds every condition list must meet, whoever built it.
pub(crate) fn validate_conditions(conditions: &[DeckOddsCondition]) -> Result<(), AppError> {
    if conditions.is_empty() {
        return Err(invalid(
            "name at least one condition, e.g. conditions=2:lands;1:role:ramp",
        ));
    }
    if conditions.len() > MAX_ODDS_CONDITIONS {
        return Err(invalid(format!(
            "at most {MAX_ODDS_CONDITIONS} conditions can be combined"
        )));
    }
    for (index, condition) in conditions.iter().enumerate() {
        let at = index + 1;
        if !(0..=MAX_CONDITION_COUNT).contains(&condition.min) {
            return Err(invalid(format!(
                "condition {at}: min must be between 0 and {MAX_CONDITION_COUNT}"
            )));
        }
        match condition.max {
            Some(max) if !(condition.min..=MAX_CONDITION_COUNT).contains(&max) => {
                return Err(invalid(format!(
                    "condition {at}: max must be between min ({}) and {MAX_CONDITION_COUNT}",
                    condition.min
                )));
            }
            None if condition.min == 0 => {
                return Err(invalid(format!(
                    "condition {at}: at least 0 always holds — give a min of 1 or more, or a max"
                )));
            }
            _ => {}
        }
        match &condition.group {
            DeckOddsGroup::Cards { names } => {
                if names.is_empty() {
                    return Err(invalid(format!(
                        "condition {at}: cards: name at least one card"
                    )));
                }
                if names.len() > MAX_GROUP_NAMES {
                    return Err(invalid(format!(
                        "condition {at}: a cards group lists at most {MAX_GROUP_NAMES} names"
                    )));
                }
                for name in names {
                    check_name(at, "card", name)?;
                }
            }
            DeckOddsGroup::Section { name } => check_name(at, "section", name)?,
            // An upper bound on a role group would undo its floor: a card the grammar left
            // out can push the true count *over* a max, so "at most" could only be a ceiling
            // on nothing. Refused, so every role answer stays a floor.
            DeckOddsGroup::Role { .. } if condition.max.is_some() => {
                return Err(invalid(format!(
                    "condition {at}: a role group takes no max — the role grammar leaves out \
                     cards it is unsure of, so its count is a floor and an upper bound on it \
                     could not be honoured"
                )));
            }
            DeckOddsGroup::Role { .. } | DeckOddsGroup::Lands => {}
        }
    }
    Ok(())
}

fn check_name(at: usize, what: &str, name: &str) -> Result<(), AppError> {
    if name.trim().is_empty() {
        return Err(invalid(format!("condition {at}: a {what} name is blank")));
    }
    if name.trim().chars().count() > MAX_ODDS_NAME_CHARS {
        return Err(invalid(format!(
            "condition {at}: a {what} name is longer than {MAX_ODDS_NAME_CHARS} characters"
        )));
    }
    Ok(())
}

/// Split `raw` on every `separator` not escaped by a `\`, keeping escapes in the pieces (a
/// later split or [`unescape`] consumes them).
fn split_unescaped(raw: &str, separator: char) -> Vec<String> {
    let mut pieces = Vec::new();
    let mut current = String::new();
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            current.push(c);
            if let Some(escaped) = chars.next() {
                current.push(escaped);
            }
        } else if c == separator {
            pieces.push(std::mem::take(&mut current));
        } else {
            current.push(c);
        }
    }
    pieces.push(current);
    pieces
}

/// Drop the escaping `\`s: `\x` is `x` (a trailing lone `\` is kept as itself).
fn unescape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            out.push(chars.next().unwrap_or('\\'));
        } else {
            out.push(c);
        }
    }
    out
}

fn parse_count(at: usize, raw: &str) -> Result<(i64, Option<i64>), AppError> {
    let number = |part: &str| {
        part.trim().parse::<i64>().map_err(|_| {
            invalid(format!(
                "condition {at}: \"{raw}\" is not a count — write min or min-max, e.g. 2 or 1-3"
            ))
        })
    };
    match raw.split_once('-') {
        Some((min, max)) => Ok((number(min)?, Some(number(max)?))),
        None => Ok((number(raw)?, None)),
    }
}

/// Parse the `conditions` grammar (see the module header). Bounds are [`validate_conditions`]'
/// job; this refuses only what it cannot read.
pub(crate) fn parse_conditions(raw: &str) -> Result<Vec<DeckOddsCondition>, AppError> {
    if raw.len() > MAX_CONDITIONS_BYTES {
        return Err(invalid("conditions is too long"));
    }
    let pieces: Vec<String> = split_unescaped(raw, ';')
        .into_iter()
        .filter(|piece| !piece.trim().is_empty())
        .collect();
    if pieces.len() > MAX_ODDS_CONDITIONS {
        return Err(invalid(format!(
            "at most {MAX_ODDS_CONDITIONS} conditions can be combined"
        )));
    }
    pieces
        .iter()
        .enumerate()
        .map(|(index, piece)| parse_condition(index + 1, piece.trim()))
        .collect()
}

fn parse_condition(at: usize, piece: &str) -> Result<DeckOddsCondition, AppError> {
    let shape = || {
        invalid(format!(
            "condition {at}: \"{piece}\" is not <min>[-<max>]:<group>, where a group is lands, \
             role:<role>, section:<name> or cards:<name>|<name>"
        ))
    };
    let (count, group) = piece.split_once(':').ok_or_else(shape)?;
    let (min, max) = parse_count(at, count)?;
    let (kind, argument) = match group.split_once(':') {
        Some((kind, argument)) => (kind.trim(), Some(argument)),
        None => (group.trim(), None),
    };
    let group = match (kind.to_ascii_lowercase().as_str(), argument) {
        ("lands", None) => DeckOddsGroup::Lands,
        ("role", Some(role)) => {
            let role = unescape(role);
            let role = role.trim();
            DeckOddsGroup::Role {
                role: DeckRole::from_slug(role).ok_or_else(|| {
                    invalid(format!(
                        "condition {at}: unknown role \"{role}\" — one of: {}",
                        DeckRole::slugs().join(", ")
                    ))
                })?,
            }
        }
        ("section", Some(name)) => DeckOddsGroup::Section {
            name: unescape(name).trim().to_string(),
        },
        ("cards", Some(names)) => DeckOddsGroup::Cards {
            names: split_unescaped(names, '|')
                .iter()
                .map(|name| unescape(name).trim().to_string())
                .filter(|name| !name.is_empty())
                .collect(),
        },
        _ => return Err(shape()),
    };
    Ok(DeckOddsCondition { group, min, max })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(raw: &str) -> Vec<DeckOddsCondition> {
        parse_conditions(raw).unwrap_or_else(|e| panic!("{raw}: {e:?}"))
    }

    fn message(result: Result<impl std::fmt::Debug, AppError>) -> String {
        match result {
            Err(AppError::Validation(message)) => message,
            other => panic!("expected a 422, got {other:?}"),
        }
    }

    #[test]
    fn reads_every_group_and_both_count_forms() {
        let conditions =
            parsed("2:lands; 1:role:ramp ;1-2:cards:Sol Ring|Arcane Signet;0-1:section:Main deck");
        assert_eq!(
            conditions,
            vec![
                DeckOddsCondition {
                    group: DeckOddsGroup::Lands,
                    min: 2,
                    max: None
                },
                DeckOddsCondition {
                    group: DeckOddsGroup::Role {
                        role: DeckRole::Ramp
                    },
                    min: 1,
                    max: None
                },
                DeckOddsCondition {
                    group: DeckOddsGroup::Cards {
                        names: vec!["Sol Ring".into(), "Arcane Signet".into()]
                    },
                    min: 1,
                    max: Some(2)
                },
                DeckOddsCondition {
                    group: DeckOddsGroup::Section {
                        name: "Main deck".into()
                    },
                    min: 0,
                    max: Some(1)
                },
            ]
        );
        assert!(validate_conditions(&conditions).is_ok());
    }

    #[test]
    fn a_name_keeps_its_colons_hyphens_and_escaped_separators() {
        let conditions = parsed(r"1:cards:Circle of Protection: Red|Who\|What\|When|A\;B\\C");
        assert_eq!(
            conditions[0].group,
            DeckOddsGroup::Cards {
                names: vec![
                    "Circle of Protection: Red".into(),
                    "Who|What|When".into(),
                    r"A;B\C".into()
                ]
            }
        );
        let section = parsed(r"1:section:Lands: basics \; utility");
        assert_eq!(
            section[0].group,
            DeckOddsGroup::Section {
                name: "Lands: basics ; utility".into()
            }
        );
    }

    #[test]
    fn refuses_what_it_cannot_read() {
        for bad in [
            "lands",
            "x:lands",
            "2:land",
            "2:lands:extra",
            "1:role",
            "1:role:mana",
            "1:cards",
            "1-:lands",
            "a-2:lands",
        ] {
            assert!(parse_conditions(bad).is_err(), "{bad}");
        }
        assert!(message(parse_conditions("1:role:mana")).contains("ramp, card_draw"));
        assert!(parse_conditions(&"x".repeat(MAX_CONDITIONS_BYTES + 1)).is_err());
        // Blank pieces are skipped, so a trailing `;` is fine; none at all is empty.
        assert_eq!(parsed("2:lands;").len(), 1);
        assert!(parsed("").is_empty());
    }

    #[test]
    fn the_bounds_are_422s() {
        let check = |raw: &str| validate_conditions(&parsed(raw));
        assert!(message(check("")).contains("at least one condition"));
        assert!(
            message(parse_conditions("1:lands;1:lands;1:lands;1:lands;1:lands"))
                .contains("at most 4")
        );
        assert!(check("1:lands;1:lands;1:lands;1:lands").is_ok());
        assert!(message(check("9:lands")).contains("min"));
        assert!(check("8:lands").is_ok());
        assert!(message(check("3-2:lands")).contains("max"));
        assert!(message(check("1-9:lands")).contains("max"));
        assert!(message(check("0:lands")).contains("always holds"));
        assert!(check("0-0:lands").is_ok());
        assert!(message(check("1-2:role:ramp")).contains("no max"));
        let names = vec!["Card"; MAX_GROUP_NAMES + 1].join("|");
        assert!(message(check(&format!("1:cards:{names}"))).contains("at most 20"));
        let long = "x".repeat(MAX_ODDS_NAME_CHARS + 1);
        assert!(message(check(&format!("1:cards:{long}"))).contains("longer"));
        assert!(message(check(&format!("1:section:{long}"))).contains("longer"));
        assert!(message(check("1:section: ")).contains("blank"));

        assert!(validate_cards_seen(None).is_ok());
        assert!(validate_cards_seen(Some(30)).is_ok());
        for bad in [0, 31, -1] {
            assert!(message(validate_cards_seen(Some(bad))).contains("cards_seen"));
        }
    }

    #[test]
    fn params_parse_then_validate() {
        let params = OddsParams {
            conditions: Some("2:lands".into()),
            sections: Some("1,2".into()),
            cards_seen: Some(9),
        };
        let request = params.parse().unwrap();
        assert_eq!(request.conditions.len(), 1);
        assert_eq!(request.sections.as_deref(), Some("1,2"));
        assert_eq!(request.cards_seen, Some(9));
        assert!(OddsParams::default().parse().is_err());
        let over = OddsParams {
            conditions: Some("2:lands".into()),
            cards_seen: Some(31),
            ..OddsParams::default()
        };
        assert!(over.parse().is_err());
    }
}
