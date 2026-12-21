//! What a **slip** says — a text-only print that needs no catalog card: a tabletop helper
//! (The Monarch, The Initiative, Day/Night, City's Blessing, The Ring) or a custom token the
//! user types (a name, a type line, rules text, P/T). Pure: a [`SlipSpec`] in, a text-only
//! [`PrintPlan`] out, which goes through the one card renderer
//! ([`super::render::render_card`], no art slots) and the one queue like any card print.
//!
//! The helper wording is fixed here — a change to it is a code change. It follows the
//! official helper cards, consistent with the vendored Comprehensive Rules (the monarch 726,
//! the initiative 727, day and night 732 / 502.2, the city's blessing 702.131, the Ring
//! tempts you 701.54). A custom slip's fields are cleaned (control and bidi characters
//! dropped, trimmed) and bounded by [`custom_slip`] — a `422`, never truncated.

use super::render::content::{PrintFace, PrintPlan};
use crate::{devices::clean_optional, error::AppError, text::is_stripped_from_display};

/// Longest custom-token name (characters, after cleaning).
pub const CUSTOM_NAME_MAX: usize = 60;
/// Longest custom-token type line.
pub const CUSTOM_TYPE_LINE_MAX: usize = 60;
/// Longest custom-token rules text (newlines kept as paragraph breaks).
pub const CUSTOM_TEXT_MAX: usize = 500;
/// Longest power or toughness (`3`, `*`, `1+*`, `X`).
pub const CUSTOM_PT_MAX: usize = 4;

/// Footer of a helper slip (no set or collector number: it is not a catalog card).
const HELPER_FOOTER: &str = "Tabletop helper";
/// Footer of a custom slip.
const CUSTOM_FOOTER: &str = "Custom token";

/// The built-in tabletop helpers. The ids are a wire vocabulary: never renamed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HelperSlip {
    Monarch,
    Initiative,
    DayNight,
    CitysBlessing,
    Ring,
}

impl HelperSlip {
    /// Every helper, in picker order.
    pub const ALL: [HelperSlip; 5] = [
        Self::Monarch,
        Self::Initiative,
        Self::DayNight,
        Self::CitysBlessing,
        Self::Ring,
    ];

    /// The stable wire id.
    pub fn id(self) -> &'static str {
        match self {
            Self::Monarch => "monarch",
            Self::Initiative => "initiative",
            Self::DayNight => "day_night",
            Self::CitysBlessing => "citys_blessing",
            Self::Ring => "ring",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|helper| helper.id() == id)
    }

    /// The display name (the picker's label and the job title).
    pub fn name(self) -> &'static str {
        match self {
            Self::Monarch => "The Monarch",
            Self::Initiative => "The Initiative",
            Self::DayNight => "Day / Night",
            Self::CitysBlessing => "City's Blessing",
            Self::Ring => "The Ring Tempts You",
        }
    }

    /// One line for the picker.
    pub fn summary(self) -> &'static str {
        match self {
            Self::Monarch => "Draw at your end step; combat damage to you takes the crown.",
            Self::Initiative => {
                "Venture into Undercity; combat damage to you takes the initiative."
            }
            Self::DayNight => "Both sides on one strip, with when it changes.",
            Self::CitysBlessing => "Ascend's blessing: yours for the rest of the game.",
            Self::Ring => "Your Ring-bearer and the four abilities the Ring gains.",
        }
    }

    /// The printed faces: (name, type-line label, rules text).
    fn faces(self) -> &'static [(&'static str, &'static str, &'static str)] {
        match self {
            Self::Monarch => &[(
                "The Monarch",
                "Player designation",
                "At the beginning of your end step, draw a card.\n\
                 Whenever a creature deals combat damage to you, its controller becomes the \
                 monarch.",
            )],
            Self::Initiative => &[(
                "The Initiative",
                "Player designation",
                "Whenever one or more creatures a player controls deal combat damage to you, \
                 that player takes the initiative.\n\
                 Whenever you take the initiative and at the beginning of your upkeep, venture \
                 into Undercity. (Enter the first room or advance to the next room.)",
            )],
            Self::DayNight => &[
                (
                    "Day",
                    "Game designation",
                    "If a player casts no spells during their own turn, it becomes night next \
                     turn.",
                ),
                (
                    "Night",
                    "Game designation",
                    "If a player casts two or more spells during their own turn, it becomes day \
                     next turn.",
                ),
            ],
            Self::CitysBlessing => &[(
                "City's Blessing",
                "Player designation",
                "You have the city's blessing for the rest of the game.\n\
                 (Ascend: if you control ten or more permanents, you get the city's blessing. \
                 Any number of players may have it.)",
            )],
            Self::Ring => &[(
                "The Ring",
                "Emblem",
                "Each time the Ring tempts you, choose a creature you control. It becomes \
                 your Ring-bearer.\n\
                 The Ring has each ability below once it has tempted you that many times.\n\
                 1 — Your Ring-bearer is legendary and can't be blocked by creatures with \
                 greater power.\n\
                 2 — Whenever your Ring-bearer attacks, draw a card, then discard a card.\n\
                 3 — Whenever your Ring-bearer becomes blocked by a creature, that creature's \
                 controller sacrifices it at end of combat.\n\
                 4 — Whenever your Ring-bearer deals combat damage to a player, each opponent \
                 loses 3 life.",
            )],
        }
    }

    fn plan(self) -> PrintPlan {
        let faces = self
            .faces()
            .iter()
            .map(|(name, type_line, text)| PrintFace {
                name: (*name).to_string(),
                mana_cost: None,
                type_line: Some((*type_line).to_string()),
                oracle_text: Some((*text).to_string()),
                power: None,
                toughness: None,
                loyalty: None,
                art: None,
            })
            .collect();
        PrintPlan {
            faces,
            art: Vec::new(),
            footer: HELPER_FOOTER.to_string(),
            title: self.name().to_string(),
        }
    }
}

/// A custom token, already cleaned and bounded ([`custom_slip`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomSlip {
    pub name: String,
    pub type_line: Option<String>,
    pub text: Option<String>,
    /// Power and toughness: both or neither.
    pub pt: Option<(String, String)>,
}

/// What to print.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SlipSpec {
    Helper(HelperSlip),
    Custom(CustomSlip),
}

impl SlipSpec {
    /// The text-only print plan (no art slots).
    pub fn plan(&self) -> PrintPlan {
        match self {
            Self::Helper(helper) => helper.plan(),
            Self::Custom(custom) => {
                let (power, toughness) = custom.pt.clone().unzip();
                PrintPlan {
                    faces: vec![PrintFace {
                        name: custom.name.clone(),
                        mana_cost: None,
                        type_line: custom.type_line.clone(),
                        oracle_text: custom.text.clone(),
                        power,
                        toughness,
                        loyalty: None,
                        art: None,
                    }],
                    art: Vec::new(),
                    footer: CUSTOM_FOOTER.to_string(),
                    title: custom.name.chars().take(100).collect(),
                }
            }
        }
    }
}

/// The raw custom-token fields as a request carries them.
#[derive(Debug, Clone, Copy, Default)]
pub struct CustomSlipInput<'a> {
    pub name: &'a str,
    pub type_line: Option<&'a str>,
    pub text: Option<&'a str>,
    pub power: Option<&'a str>,
    pub toughness: Option<&'a str>,
}

/// Rules text: control and bidi characters dropped except the newline (a paragraph break;
/// `\r\n` and `\r` count as one), each line trimmed, blank lines dropped. `None` when
/// nothing is left; longer than [`CUSTOM_TEXT_MAX`] is a `422`.
fn clean_text(raw: Option<&str>) -> Result<Option<String>, AppError> {
    let Some(raw) = raw else {
        return Ok(None);
    };
    let unified = raw.replace("\r\n", "\n").replace('\r', "\n");
    let cleaned: String = unified
        .chars()
        .filter(|&c| c == '\n' || !is_stripped_from_display(c))
        .collect();
    let lines: Vec<&str> = cleaned
        .split('\n')
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    if lines.is_empty() {
        return Ok(None);
    }
    let text = lines.join("\n");
    if text.chars().count() > CUSTOM_TEXT_MAX {
        return Err(AppError::Validation(format!(
            "text must be at most {CUSTOM_TEXT_MAX} characters"
        )));
    }
    Ok(Some(text))
}

fn clean_stat(raw: Option<&str>, field: &str) -> Result<Option<String>, AppError> {
    let stat = clean_optional(raw, field, CUSTOM_PT_MAX)?;
    if stat
        .as_deref()
        .is_some_and(|s| s.chars().any(char::is_whitespace))
    {
        return Err(AppError::Validation(format!(
            "{field} must not contain spaces"
        )));
    }
    Ok(stat)
}

/// Clean and bound a custom token (`422` on any violation, never truncated): `name` 1–60
/// characters, `type_line` ≤ 60, `text` ≤ 500, `power` / `toughness` ≤ 4 each without
/// spaces and both or neither. A blank optional field is absent.
pub fn custom_slip(input: CustomSlipInput<'_>) -> Result<CustomSlip, AppError> {
    let name = clean_optional(Some(input.name), "name", CUSTOM_NAME_MAX)?
        .ok_or_else(|| AppError::Validation("name must not be empty".to_string()))?;
    let type_line = clean_optional(input.type_line, "type_line", CUSTOM_TYPE_LINE_MAX)?;
    let text = clean_text(input.text)?;
    let pt = match (
        clean_stat(input.power, "power")?,
        clean_stat(input.toughness, "toughness")?,
    ) {
        (Some(power), Some(toughness)) => Some((power, toughness)),
        (None, None) => None,
        _ => {
            return Err(AppError::Validation(
                "send both power and toughness, or neither".to_string(),
            ));
        }
    };
    Ok(CustomSlip {
        name,
        type_line,
        text,
        pt,
    })
}

/// The helper named by a wire id (`422` listing the valid ids otherwise).
pub fn helper_slip(id: &str) -> Result<HelperSlip, AppError> {
    HelperSlip::from_id(id.trim()).ok_or_else(|| {
        let ids: Vec<&str> = HelperSlip::ALL.iter().map(|h| h.id()).collect();
        AppError::Validation(format!("helper must be one of: {}", ids.join(", ")))
    })
}

/// Exactly one of a helper id or a custom token (`422` for both or neither).
pub fn slip_spec(
    helper: Option<&str>,
    custom: Option<CustomSlipInput<'_>>,
) -> Result<SlipSpec, AppError> {
    match (helper, custom) {
        (Some(id), None) => Ok(SlipSpec::Helper(helper_slip(id)?)),
        (None, Some(input)) => Ok(SlipSpec::Custom(custom_slip(input)?)),
        _ => Err(AppError::Validation(
            "send exactly one of helper or custom".to_string(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::printers::{
        raster::{BYTES_PER_ROW, MAX_HEIGHT_DOTS},
        render::{layout::PresetName, render_card},
    };

    fn input(name: &str) -> CustomSlipInput<'_> {
        CustomSlipInput {
            name,
            ..Default::default()
        }
    }

    fn message(err: AppError) -> String {
        match err {
            AppError::Validation(message) => message,
            other => panic!("not a 422: {other:?}"),
        }
    }

    #[test]
    fn helper_ids_round_trip_and_are_unique() {
        let mut seen = std::collections::HashSet::new();
        for helper in HelperSlip::ALL {
            assert!(seen.insert(helper.id()), "{}", helper.id());
            assert_eq!(HelperSlip::from_id(helper.id()), Some(helper));
            assert!(!helper.name().is_empty() && !helper.summary().is_empty());
            assert!(helper.summary().chars().count() <= 80, "{}", helper.id());
        }
        assert_eq!(HelperSlip::from_id("Monarch"), None);
        let err = message(helper_slip("dungeon").expect_err("unknown"));
        assert!(err.contains("monarch, initiative, day_night, citys_blessing, ring"));
        assert_eq!(helper_slip(" ring ").ok(), Some(HelperSlip::Ring));
    }

    #[test]
    fn every_helper_renders_deterministically_at_the_regular_size() {
        for helper in HelperSlip::ALL {
            let plan = SlipSpec::Helper(helper).plan();
            assert!(plan.art.is_empty());
            assert_eq!(plan.title, helper.name());
            let first = render_card(&plan, &[]).expect("fits");
            assert_eq!(first, render_card(&plan, &[]).expect("fits"));
            assert_eq!(first.preset, Some(PresetName::Regular), "{}", helper.id());
            assert_eq!((first.art_slots, first.missing_art), (0, 0));
            assert_eq!(first.raster.len(), BYTES_PER_ROW * first.height);
            assert!(first.height > 100 && first.height < 800, "{}", first.height);
        }
        // Day / Night: both sides on one strip.
        assert_eq!(SlipSpec::Helper(HelperSlip::DayNight).plan().faces.len(), 2);
    }

    #[test]
    fn exactly_one_of_helper_or_custom() {
        assert!(slip_spec(None, None).is_err());
        assert!(slip_spec(Some("monarch"), Some(input("Beast"))).is_err());
        assert_eq!(
            slip_spec(Some("monarch"), None).ok(),
            Some(SlipSpec::Helper(HelperSlip::Monarch))
        );
        assert!(matches!(
            slip_spec(None, Some(input("Beast"))),
            Ok(SlipSpec::Custom(_))
        ));
    }

    #[test]
    fn custom_fields_are_cleaned_and_bounded_never_truncated() {
        // Required name, bounded fields.
        assert!(custom_slip(input("")).is_err());
        assert!(custom_slip(input(" \u{202E}\t ")).is_err());
        assert!(custom_slip(input(&"n".repeat(CUSTOM_NAME_MAX))).is_ok());
        assert!(custom_slip(input(&"n".repeat(CUSTOM_NAME_MAX + 1))).is_err());
        let long_type = "t".repeat(CUSTOM_TYPE_LINE_MAX + 1);
        assert!(
            custom_slip(CustomSlipInput {
                type_line: Some(&long_type),
                ..input("Beast")
            })
            .is_err()
        );
        let long_text = "x".repeat(CUSTOM_TEXT_MAX + 1);
        assert!(
            custom_slip(CustomSlipInput {
                text: Some(&long_text),
                ..input("Beast")
            })
            .is_err()
        );
        // P without T (and the other way round), overlong or spaced stats.
        for (power, toughness) in [
            (Some("3"), None),
            (None, Some("3")),
            (Some("3"), Some("   ")),
            (Some("12345"), Some("1")),
            (Some("1 2"), Some("1")),
        ] {
            let err = custom_slip(CustomSlipInput {
                power,
                toughness,
                ..input("Beast")
            })
            .expect_err("refused");
            assert!(matches!(err, AppError::Validation(_)));
        }
        // Control and bidi characters dropped, trimmed; blanks absent; newlines kept.
        let slip = custom_slip(CustomSlipInput {
            name: "  Be\u{202E}ast\u{7}  ",
            type_line: Some("   "),
            text: Some("  Trample \r\n\r\n\u{2066}Haste\t\n  "),
            power: Some(" 3 "),
            toughness: Some("3"),
        })
        .expect("valid");
        assert_eq!(slip.name, "Beast");
        assert_eq!(slip.type_line, None);
        assert_eq!(slip.text.as_deref(), Some("Trample\nHaste"));
        assert_eq!(slip.pt, Some(("3".to_string(), "3".to_string())));
        let bare = custom_slip(CustomSlipInput {
            text: Some("\n \n"),
            power: Some(""),
            toughness: Some(""),
            ..input("Copy of Sol Ring")
        })
        .expect("valid");
        assert_eq!((bare.text, bare.pt), (None, None));
    }

    #[test]
    fn a_custom_slip_prints_its_pt_box_and_the_largest_one_fits() {
        let beast = SlipSpec::Custom(
            custom_slip(CustomSlipInput {
                type_line: Some("Token Creature — Beast"),
                power: Some("3"),
                toughness: Some("3"),
                ..input("Beast")
            })
            .expect("valid"),
        );
        let plan = beast.plan();
        assert_eq!(
            crate::printers::render::layout::stats_label(&plan.faces[0]).as_deref(),
            Some("3/3")
        );
        assert_eq!(plan.footer, CUSTOM_FOOTER);
        let with_box = render_card(&plan, &[]).expect("fits");
        let mut no_box = plan.clone();
        no_box.faces[0].power = None;
        no_box.faces[0].toughness = None;
        assert!(with_box.height > render_card(&no_box, &[]).expect("fits").height);

        // Every field at its cap, in wide letters: still one strip (about 1,000 rows).
        let name = "W".repeat(CUSTOM_NAME_MAX);
        let type_line = "W".repeat(CUSTOM_TYPE_LINE_MAX);
        let text = "Wwww mmmm ".repeat(CUSTOM_TEXT_MAX / 10);
        let largest = SlipSpec::Custom(
            custom_slip(CustomSlipInput {
                name: &name,
                type_line: Some(&type_line),
                text: Some(&text),
                power: Some("*+*+"),
                toughness: Some("*+*+"),
            })
            .expect("valid"),
        );
        let print = render_card(&largest.plan(), &[]).expect("fits");
        assert!(print.height < MAX_HEIGHT_DOTS as usize, "{}", print.height);

        // Hundreds of one-letter paragraphs within the cap don't fit: a clean refusal.
        let lines = "a\n".repeat(CUSTOM_TEXT_MAX / 2);
        let tall = SlipSpec::Custom(
            custom_slip(CustomSlipInput {
                text: Some(&lines),
                ..input("Tall")
            })
            .expect("valid"),
        );
        assert!(render_card(&tall.plan(), &[]).is_err());
    }
}
