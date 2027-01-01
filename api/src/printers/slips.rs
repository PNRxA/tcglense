//! What a **slip** says — a print that is not a catalog card's: a tabletop helper
//! (The Monarch, The Initiative, Day/Night, City's Blessing, The Ring) or a custom token the
//! user types (a name, a type line, rules text, P/T), which may borrow the art of a catalog
//! card ([`SlipArt`]). Pure: a [`SlipSpec`] in, a [`PrintPlan`] out, which goes through the one
//! card renderer ([`super::render::render_card`]) and the one queue like any card print. The
//! plan only declares the art slot; [`super::print::render_slip_for`] finds the card and loads
//! its crop.
//!
//! The helper wording is fixed here — a change to it is a code change. It follows the
//! official helper cards, consistent with the vendored Comprehensive Rules (the monarch 726,
//! the initiative 727, day and night 732 / 502.2, the city's blessing 702.131, the Ring
//! tempts you 701.54). A custom slip's fields are cleaned (whitespace to single spaces, control
//! and bidi characters dropped, trimmed) and bounded by [`custom_slip`] — a `422`, never
//! truncated — as are a `{…}` symbol too long to fit the strip and a character the embedded
//! fonts can't draw ([`super::render::fonts::Fonts::can_print`]).

use std::sync::LazyLock;

use regex::Regex;

use super::{
    print::check_card_id,
    render::{
        content::{ArtSource, PrintFace, PrintPlan},
        fonts::FONTS,
    },
};
use crate::{error::AppError, text::is_stripped_from_display};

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
    /// The catalog card whose art prints above the type line.
    pub art: Option<SlipArt>,
}

/// The catalog card a custom token borrows its art from: its shape checked, not yet looked up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlipArt {
    pub game: String,
    /// The printing's external id.
    pub card_id: String,
}

/// What to print.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SlipSpec {
    Helper(HelperSlip),
    Custom(CustomSlip),
}

impl SlipSpec {
    /// The card whose art this slip prints, if any (never a helper's).
    pub fn art(&self) -> Option<&SlipArt> {
        match self {
            Self::Helper(_) => None,
            Self::Custom(custom) => custom.art.as_ref(),
        }
    }

    /// The print plan: one art slot for a custom token with art (the card's own image, which
    /// for a card with several is its front face's), none otherwise.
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
                        art: custom.art.as_ref().map(|_| 0),
                    }],
                    art: custom
                        .art
                        .iter()
                        .map(|_| ArtSource { face: None })
                        .collect(),
                    footer: CUSTOM_FOOTER.to_string(),
                    title: custom.name.chars().take(100).collect(),
                }
            }
        }
    }
}

/// The footer of a custom slip printed with a card's art: it credits the illustrator, unless
/// the card names none or the name has a character the fonts can't draw.
pub fn art_footer(artist: Option<&str>) -> String {
    artist
        .map(clean_line)
        .filter(|name| !name.is_empty() && name.chars().all(|c| FONTS.can_print(c)))
        .map_or_else(
            || CUSTOM_FOOTER.to_string(),
            |name| format!("{CUSTOM_FOOTER} · Art: {name}"),
        )
}

/// The raw custom-token fields as a request carries them.
#[derive(Debug, Clone, Copy, Default)]
pub struct CustomSlipInput<'a> {
    pub name: &'a str,
    pub type_line: Option<&'a str>,
    pub text: Option<&'a str>,
    pub power: Option<&'a str>,
    pub toughness: Option<&'a str>,
    pub art: Option<SlipArtInput<'a>>,
}

/// The raw art choice: the card's game and external id.
#[derive(Debug, Clone, Copy)]
pub struct SlipArtInput<'a> {
    pub game: &'a str,
    pub card_id: &'a str,
}

/// One line of display text: every whitespace character (a tab included) becomes a space
/// first — so pasted `Haste\tTrample` keeps its two words — then the remaining control and
/// bidi characters are dropped, runs of spaces collapse to one and the ends are trimmed.
fn clean_line(raw: &str) -> String {
    let spaced: String = raw
        .chars()
        .filter_map(|c| {
            if c.is_whitespace() {
                Some(' ')
            } else if is_stripped_from_display(c) {
                None
            } else {
                Some(c)
            }
        })
        .collect();
    spaced
        .split(' ')
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// An optional one-line field ([`clean_line`]): blank = absent, longer than `max` a `422`.
fn clean_field(raw: Option<&str>, field: &str, max: usize) -> Result<Option<String>, AppError> {
    let cleaned = raw.map(clean_line).filter(|line| !line.is_empty());
    if cleaned
        .as_ref()
        .is_some_and(|line| line.chars().count() > max)
    {
        return Err(AppError::Validation(format!(
            "{field} must be at most {max} characters"
        )));
    }
    Ok(cleaned)
}

/// `{…}` spans as the rules tokenizer sees them (its `SYMBOL_RE`), plus the empty `{}`. A lone
/// `{` or `}` is plain text.
static BRACES: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\{([^{}]*)\}").expect("valid brace regex"));

/// Longest body of a `{…}` symbol in a custom slip's text (`{1000000}` aside, real symbols are
/// at most `{2/W}`-sized). A longer body would print as one unbreakable label wider than the
/// strip — clipped, i.e. truncated — so it is refused.
pub const SYMBOL_BODY_MAX: usize = 5;

/// `422` naming the first character no text face can draw (it would print as a box).
fn check_printable(field: &str, text: &str) -> Result<(), AppError> {
    match text.chars().find(|&c| !FONTS.can_print(c)) {
        Some(c) => Err(unprintable(field, c)),
        None => Ok(()),
    }
}

fn unprintable(field: &str, c: char) -> AppError {
    AppError::Validation(format!(
        "{field} has a character the printer can't print: \"{c}\" (U+{:04X}); its font has \
         Latin letters and common punctuation only",
        c as u32
    ))
}

/// The rules text's symbols: every `{…}` body 1–[`SYMBOL_BODY_MAX`] characters without
/// whitespace, and printable (a Mana glyph, or a label in printable characters); everything
/// outside them printable.
fn check_text(text: &str) -> Result<(), AppError> {
    let mut last = 0;
    for m in BRACES.captures_iter(text) {
        let (whole, body) = (m.get(0).map_or("", |w| w.as_str()), &m[1]);
        let start = m.get(0).map_or(last, |w| w.start());
        check_printable("text", &text[last..start])?;
        let len = body.chars().count();
        if len == 0 || len > SYMBOL_BODY_MAX || body.chars().any(char::is_whitespace) {
            return Err(AppError::Validation(format!(
                "text has an unsupported symbol {whole}: symbols in braces are short, like {{T}} \
                 or {{2/W}}"
            )));
        }
        if !FONTS.can_print_symbol(body) {
            let c = body.chars().find(|&c| !FONTS.can_print(c)).unwrap_or('{');
            return Err(unprintable("text", c));
        }
        last = start + whole.len();
    }
    check_printable("text", &text[last..])
}

/// Rules text: `\r\n` / `\r` become a newline (a paragraph break), each line is cleaned as
/// [`clean_line`] and blank lines dropped. `None` when nothing is left; longer than
/// [`CUSTOM_TEXT_MAX`] is a `422`, as is a bad `{…}` symbol or an unprintable character
/// ([`check_text`]).
fn clean_text(raw: Option<&str>) -> Result<Option<String>, AppError> {
    let Some(raw) = raw else {
        return Ok(None);
    };
    let unified = raw.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<String> = unified
        .split('\n')
        .map(clean_line)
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
    check_text(&text)?;
    Ok(Some(text))
}

/// Power or toughness: whitespace anywhere inside (a tab included) is judged on the raw,
/// trimmed input — `1\t2` is refused, never glued into `12`; then control and bidi
/// characters are dropped and the length bounded.
fn clean_stat(raw: Option<&str>, field: &str) -> Result<Option<String>, AppError> {
    let Some(raw) = raw.map(str::trim) else {
        return Ok(None);
    };
    if raw.chars().any(char::is_whitespace) {
        return Err(AppError::Validation(format!(
            "{field} must not contain spaces"
        )));
    }
    let stat: String = raw
        .chars()
        .filter(|&c| !is_stripped_from_display(c))
        .collect();
    if stat.is_empty() {
        return Ok(None);
    }
    if stat.chars().count() > CUSTOM_PT_MAX {
        return Err(AppError::Validation(format!(
            "{field} must be at most {CUSTOM_PT_MAX} characters"
        )));
    }
    check_printable(field, &stat)?;
    Ok(Some(stat))
}

/// Clean and bound a custom token (`422` on any violation, never truncated): `name` 1–60
/// characters, `type_line` ≤ 60, `text` ≤ 500 (its `{…}` symbols short), `power` /
/// `toughness` ≤ 4 each without spaces and both or neither; every character printable by the
/// embedded fonts; the art card's id 1–[`MAX_CARD_ID_CHARS`](super::print::MAX_CARD_ID_CHARS)
/// characters (whether it exists is the print core's to say). A blank optional text field is
/// absent.
pub fn custom_slip(input: CustomSlipInput<'_>) -> Result<CustomSlip, AppError> {
    let name = clean_field(Some(input.name), "name", CUSTOM_NAME_MAX)?
        .ok_or_else(|| AppError::Validation("name must not be empty".to_string()))?;
    // The name and type line are set as plain text (never tokenised for symbols), so a brace
    // there prints as itself and only printability is checked.
    check_printable("name", &name)?;
    let type_line = clean_field(input.type_line, "type_line", CUSTOM_TYPE_LINE_MAX)?;
    if let Some(type_line) = &type_line {
        check_printable("type_line", type_line)?;
    }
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
    let art = input
        .art
        .map(|art| {
            Ok::<_, AppError>(SlipArt {
                game: art.game.to_string(),
                card_id: check_card_id("the art's card_id", art.card_id)?.to_string(),
            })
        })
        .transpose()?;
    Ok(CustomSlip {
        name,
        type_line,
        text,
        pt,
        art,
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
        render::{
            art::ArtImage,
            layout::{DrawOp, PresetName, REGULAR_PRESET, fit_card_layout},
            render_card,
            text::Measurer,
        },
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
            art: None,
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

    fn text_slip(text: &str) -> Result<CustomSlip, AppError> {
        custom_slip(CustomSlipInput {
            text: Some(text),
            ..input("Beast")
        })
    }

    #[test]
    fn tabs_and_other_whitespace_separate_words_and_never_hide_in_a_stat() {
        let slip = custom_slip(CustomSlipInput {
            name: "Elf\tWarrior",
            type_line: Some("Token  Creature\u{a0}—\t\tElf"),
            text: Some("Haste\tTrample\r\n\u{b}Vigilance\u{c}Reach"),
            ..Default::default()
        })
        .expect("valid");
        assert_eq!(slip.name, "Elf Warrior");
        assert_eq!(slip.type_line.as_deref(), Some("Token Creature — Elf"));
        assert_eq!(slip.text.as_deref(), Some("Haste Trample\nVigilance Reach"));
        for (power, toughness) in [("1\t2", "1"), ("1", "2\u{a0}3"), ("1\n", "1\r2")] {
            let err = custom_slip(CustomSlipInput {
                power: Some(power),
                toughness: Some(toughness),
                ..input("Beast")
            })
            .expect_err("whitespace inside a stat");
            assert!(
                message(err).contains("must not contain spaces"),
                "{power:?}"
            );
        }
        // Trailing/leading whitespace on a stat is trimmed, not refused.
        let ok = custom_slip(CustomSlipInput {
            power: Some("\t2 "),
            toughness: Some(" *\t"),
            ..input("Beast")
        })
        .expect("valid");
        assert_eq!(ok.pt, Some(("2".to_string(), "*".to_string())));
    }

    #[test]
    fn a_symbol_body_is_short_and_without_spaces_and_lone_braces_are_text() {
        for ok in ["{T}: Add {C}{C}.", "{2/W}{W/U}{10}{PW}", "{12345}", "{∞}"] {
            text_slip(ok).unwrap_or_else(|err| panic!("{ok}: {err:?}"));
        }
        for bad in [
            "{}",
            "{123456}",
            "{T T}",
            "Pay {two mana}.",
            &format!("{{{}}}", "x".repeat(400)),
        ] {
            let err = message(text_slip(bad).expect_err(bad));
            assert!(err.starts_with("text has an unsupported symbol {"), "{err}");
            assert!(
                err.ends_with("symbols in braces are short, like {T} or {2/W}"),
                "{err}"
            );
        }
        assert_eq!(
            message(text_slip("Tap {twelve} now").expect_err("spaces")),
            "text has an unsupported symbol {twelve}: symbols in braces are short, like {T} or {2/W}"
        );
        // A tab inside braces is a space after cleaning: refused too.
        assert!(text_slip("{T\tT}").is_err());
        // An unmatched brace stays literal text; a long unbroken run (braces included) is
        // split across lines, never run off the strip.
        for literal in ["Costs { less", "a} b {", &format!("{{{}", "W".repeat(300))] {
            let slip = SlipSpec::Custom(text_slip(literal).expect(literal));
            let layout =
                crate::printers::render::layout::fit_card_layout(&slip.plan(), &*FONTS, &[])
                    .expect("fits");
            for op in &layout.ops {
                if let crate::printers::render::layout::DrawOp::Text { x, text, font, .. } = op {
                    let width = crate::printers::render::text::Measurer::text(&*FONTS, text, *font);
                    assert!(*x + width <= 384.5, "{literal}: {text} at {x} +{width}");
                }
            }
        }
        // Name and type line are plain text (never tokenised): braces there are just text.
        custom_slip(CustomSlipInput {
            type_line: Some("{not a symbol at all}"),
            ..input("{Beast}")
        })
        .expect("plain text");
    }

    #[test]
    fn characters_the_font_cannot_draw_are_refused_by_name() {
        let ok = custom_slip(CustomSlipInput {
            name: "Æther Spirit ½",
            type_line: Some("Token Creature — Spirit • Elf"),
            text: Some("It’s “flying” — €1 × 2… ©"),
            power: Some("½"),
            toughness: Some("1"),
            art: None,
        });
        ok.expect("Latin and common punctuation print");
        assert_eq!(
            message(custom_slip(input("Cat 猫")).expect_err("CJK")),
            "name has a character the printer can't print: \"猫\" (U+732B); its font has \
             Latin letters and common punctuation only"
        );
        for (field, slip) in [
            (
                "type_line",
                CustomSlipInput {
                    type_line: Some("Token — Ζώο"),
                    ..input("Beast")
                },
            ),
            (
                "text",
                CustomSlipInput {
                    text: Some("Flying 😀"),
                    ..input("Beast")
                },
            ),
            (
                "text",
                CustomSlipInput {
                    text: Some("Pay {猫}."),
                    ..input("Beast")
                },
            ),
            (
                "text",
                CustomSlipInput {
                    text: Some("Draw → discard"),
                    ..input("Beast")
                },
            ),
            (
                "power",
                CustomSlipInput {
                    power: Some("∞"),
                    toughness: Some("1"),
                    ..input("Beast")
                },
            ),
        ] {
            let err = message(custom_slip(slip).expect_err(field));
            assert!(
                err.starts_with(&format!("{field} has a character")),
                "{err}"
            );
        }
    }

    /// A busy picture the size of the provider's art crop.
    fn photo_pixels() -> image::RgbaImage {
        image::RgbaImage::from_fn(626, 457, |x, y| {
            let wave = ((x as f32 / 23.0).sin() + (y as f32 / 17.0).cos()) * 40.0 + 100.0;
            let noise = (x * 7919 + y * 104_729) % 61;
            let v = wave as u8 + noise as u8;
            image::Rgba([v, v / 2 + 40, 255 - v, 255])
        })
    }

    fn photo() -> ArtImage {
        ArtImage::from_rgba(photo_pixels()).expect("non-empty")
    }

    fn with_art(spec: SlipSpec) -> SlipSpec {
        match spec {
            SlipSpec::Custom(slip) => SlipSpec::Custom(CustomSlip {
                art: Some(SlipArt {
                    game: "mtg".into(),
                    card_id: "card-1".into(),
                }),
                ..slip
            }),
            helper => helper,
        }
    }

    #[test]
    fn a_custom_slip_with_art_has_one_slot_above_its_type_line_and_helpers_none() {
        let art = |card_id| {
            custom_slip(CustomSlipInput {
                art: Some(SlipArtInput {
                    game: "mtg",
                    card_id,
                }),
                ..input("Beast")
            })
        };
        let spec = SlipSpec::Custom(art(" card-1 ").expect("valid"));
        assert_eq!(spec.art().map(|art| art.card_id.as_str()), Some("card-1"));
        let plan = spec.plan();
        assert_eq!(plan.art, vec![ArtSource { face: None }]);
        assert_eq!(plan.faces[0].art, Some(0));
        let printed = render_card(&plan, &[Some(photo())]).expect("fits");
        assert_eq!((printed.art_slots, printed.missing_art), (1, 0));
        // Art that could not be had leaves exactly the text-only slip.
        let missing = render_card(&plan, &[None]).expect("fits");
        assert_eq!((missing.art_slots, missing.missing_art), (1, 1));
        let plain = SlipSpec::Custom(custom_slip(input("Beast")).expect("valid"));
        assert!(plain.art().is_none() && plain.plan().art.is_empty());
        let plain = render_card(&plain.plan(), &[]).expect("fits");
        assert_eq!(missing.raster, plain.raster);
        assert!(printed.height > plain.height + 200);
        for helper in HelperSlip::ALL {
            assert!(SlipSpec::Helper(helper).art().is_none());
        }
        for bad in [
            "",
            "  ",
            &"x".repeat(crate::printers::print::MAX_CARD_ID_CHARS + 1),
        ] {
            let err = message(art(bad).expect_err("refused"));
            assert!(err.contains("card_id must be 1 to 64 characters"), "{err}");
        }
    }

    #[test]
    fn the_footer_credits_a_printable_artist_and_wraps_a_long_one_on_the_paper() {
        assert_eq!(
            art_footer(Some("Rebecca  Guay")),
            "Custom token · Art: Rebecca Guay"
        );
        for unknown in [None, Some(" "), Some("天野喜孝")] {
            assert_eq!(art_footer(unknown), CUSTOM_FOOTER, "{unknown:?}");
        }
        // Many words, and one longer than the strip: more lines, nothing past the edge.
        for artist in [
            "Magali Villeneuve & Wayne Reynolds & Kev Walker & Volkan Baǵa".to_string(),
            "W".repeat(80),
        ] {
            let mut plan = with_art(SlipSpec::Custom(custom_slip(input("Beast")).unwrap())).plan();
            plan.footer = art_footer(Some(&artist));
            let layout = fit_card_layout(&plan, &*FONTS, &[None]).expect("fits");
            let (mut printed, mut lines) = (String::new(), std::collections::BTreeSet::new());
            for op in &layout.ops {
                if let DrawOp::Text {
                    x, y, text, font, ..
                } = op
                    && font.size == REGULAR_PRESET.footer_font.size
                {
                    assert!(x + FONTS.text(text, *font) <= 384.0, "{text}");
                    printed.push_str(text);
                    lines.insert(*y as i32);
                }
            }
            let squash = |text: &str| text.replace(' ', "");
            assert_eq!(squash(&printed), squash(&plan.footer));
            assert!(lines.len() >= 2, "{lines:?}");
        }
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
                art: None,
            })
            .expect("valid"),
        );
        let print = render_card(&largest.plan(), &[]).expect("fits");
        assert!(print.height < MAX_HEIGHT_DOTS as usize, "{}", print.height);
        let plan = with_art(largest).plan();
        let print = render_card(&plan, &[Some(photo())]).expect("fits with art too");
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

    /// A timing probe for the worst custom slips (the slip preview rides the General class on
    /// the shared render limit — `docs/tradeoffs.md`). Ignored: run with `--ignored
    /// --nocapture` (in release for the figure the docs quote).
    #[test]
    #[ignore = "timing probe"]
    fn slip_render_timing() {
        let name = "W".repeat(CUSTOM_NAME_MAX);
        let type_line = "W".repeat(CUSTOM_TYPE_LINE_MAX);
        let wide = "Wwww mmmm ".repeat(CUSTOM_TEXT_MAX / 10);
        let symbols = "{T}{2/W}{W/U} ".repeat(CUSTOM_TEXT_MAX / 14);
        let lines = "Flying {T}\n".repeat(CUSTOM_TEXT_MAX / 11);
        let mut crop = Vec::new();
        image::DynamicImage::ImageRgba8(photo_pixels())
            .into_rgb8()
            .write_to(
                &mut std::io::Cursor::new(&mut crop),
                image::ImageFormat::Jpeg,
            )
            .expect("jpeg");
        let cases: Vec<(&str, PrintPlan)> = vec![
            ("helper ring", SlipSpec::Helper(HelperSlip::Ring).plan()),
            ("wide text at cap", wide_slip(&name, &type_line, &wide)),
            ("symbols at cap", wide_slip(&name, &type_line, &symbols)),
            ("45 short lines", wide_slip(&name, &type_line, &lines)),
        ];
        for (label, plan) in cases {
            for art in [false, true] {
                time_slip(label, plan.clone(), art.then_some(&crop));
            }
        }
    }

    /// Time one plan, `crop` (an encoded image) decoded each time as the print core does.
    fn time_slip(label: &str, mut plan: PrintPlan, crop: Option<&Vec<u8>>) {
        if crop.is_some() {
            plan.art = vec![ArtSource { face: None }];
            plan.faces[0].art = Some(0);
        }
        let runs = 20;
        let start = std::time::Instant::now();
        let mut outcome = String::new();
        for _ in 0..runs {
            let art: Vec<_> = crop
                .map(|crop| ArtImage::decode(crop))
                .into_iter()
                .collect();
            outcome = match render_card(&plan, &art) {
                Ok(print) => format!("{} rows {:?}", print.height, print.preset),
                Err(too_long) => format!("too long ({} rows)", too_long.0),
            };
        }
        let per = start.elapsed().as_secs_f64() * 1000.0 / f64::from(runs);
        let art = if crop.is_some() { " + art" } else { "" };
        println!("{label}{art}: {per:.2} ms per render — {outcome}");
    }

    fn wide_slip(name: &str, type_line: &str, text: &str) -> PrintPlan {
        SlipSpec::Custom(
            custom_slip(CustomSlipInput {
                name,
                type_line: Some(type_line),
                text: Some(text),
                power: Some("*+*+"),
                toughness: Some("*+*+"),
                art: None,
            })
            .expect("valid"),
        )
        .plan()
    }
}
