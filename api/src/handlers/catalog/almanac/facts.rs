//! Reading one printing's stored columns into the almanac's per-card facts: its colour
//! bucket, land/creature-ness, integer power/toughness, rules-text length, coloured pips and
//! keywords. Pure string work, no DB.

use serde::Deserialize;

use crate::handlers::shared::type_line::split_type_line;

/// A card's colour bucket, by its own colours.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Bucket {
    White,
    Blue,
    Black,
    Red,
    Green,
    Multicolor,
    Colorless,
}

const COLOR_LETTERS: [char; 5] = ['W', 'U', 'B', 'R', 'G'];

impl Bucket {
    /// The bucket of a set of colour letters (`W`/`U`/`B`/`R`/`G`; anything else ignored).
    fn of_letters(letters: impl Iterator<Item = char>) -> Self {
        let mut seen = [false; 5];
        for letter in letters {
            if let Some(i) = COLOR_LETTERS.iter().position(|c| *c == letter) {
                seen[i] = true;
            }
        }
        match seen.iter().filter(|s| **s).count() {
            0 => Self::Colorless,
            1 => match seen.iter().position(|s| *s) {
                Some(0) => Self::White,
                Some(1) => Self::Blue,
                Some(2) => Self::Black,
                Some(3) => Self::Red,
                _ => Self::Green,
            },
            _ => Self::Multicolor,
        }
    }
}

/// The slice of a stored `card_faces` entry the almanac reads.
#[derive(Debug, Default, Deserialize)]
pub(super) struct FrontFace {
    #[serde(default)]
    pub mana_cost: Option<String>,
    #[serde(default)]
    pub type_line: Option<String>,
    #[serde(default)]
    pub oracle_text: Option<String>,
}

/// The front face from the stored `card_faces` JSON, when it parses.
pub(super) fn front_face(card_faces: Option<&str>) -> Option<FrontFace> {
    let faces: Vec<FrontFace> = serde_json::from_str(card_faces?).ok()?;
    faces.into_iter().next()
}

/// The front face's mana cost from the stored `card_faces` JSON, when it parses.
fn front_face_cost(card_faces: Option<&str>) -> Option<String> {
    front_face(card_faces)?.mana_cost
}

/// The mana value of a mana cost — for a printing stored without one (a `reversible_card`,
/// whose cost lives on its faces): a number counts its value, `X`/`Y`/`Z` 0, a half symbol
/// (`{HW}`) ½, a two-generic hybrid (`{2/W}`) 2, every other symbol 1. `None` for no cost.
pub(super) fn mana_value_of(cost: Option<&str>) -> Option<f64> {
    let cost = cost?.trim();
    if cost.is_empty() {
        return None;
    }
    let mut total = 0.0;
    for symbol in cost
        .split('{')
        .filter_map(|s| s.split_once('}').map(|(inner, _)| inner))
    {
        let first = symbol.split('/').next().unwrap_or(symbol);
        total += if let Ok(n) = first.parse::<f64>() {
            n
        } else if matches!(symbol, "X" | "Y" | "Z") {
            0.0
        } else if symbol.len() == 2 && symbol.starts_with('H') {
            0.5
        } else {
            1.0
        };
    }
    Some(total)
}

/// The mana cost the card is judged by: the stored top-level cost, else (a double-faced card,
/// whose cost lives per face) the front face's.
pub(super) fn mana_cost(mana_cost: Option<&str>, card_faces: Option<&str>) -> Option<String> {
    match mana_cost.filter(|c| !c.trim().is_empty()) {
        Some(cost) => Some(cost.to_string()),
        None => front_face_cost(card_faces),
    }
}

/// The colour bucket of a printing: its stored `colors` (comma-joined letters; `NULL` is
/// colourless for a single-faced card) — except a double-faced card, whose colours live per
/// face upstream and so are stored `NULL`: that one is judged by its front face's mana cost.
pub(super) fn bucket(colors: Option<&str>, card_faces: Option<&str>, cost: Option<&str>) -> Bucket {
    match colors.filter(|c| !c.trim().is_empty()) {
        Some(colors) => {
            Bucket::of_letters(colors.split(',').filter_map(|c| c.trim().chars().next()))
        }
        None if card_faces.is_some() => Bucket::of_letters(cost.unwrap_or_default().chars()),
        None => Bucket::Colorless,
    }
}

/// How many coloured mana symbols a cost holds (`{W}`, `{G/U}`, `{2/W}`, `{B/P}` each one).
pub(super) fn colored_pips(cost: Option<&str>) -> u32 {
    let Some(cost) = cost else { return 0 };
    cost.split('{')
        .filter_map(|symbol| symbol.split_once('}').map(|(inner, _)| inner))
        .filter(|inner| inner.chars().any(|c| COLOR_LETTERS.contains(&c)))
        .count() as u32
}

/// `(any face is a land, the front face is a creature)` from a type line.
pub(super) fn land_and_creature(type_line: Option<&str>) -> (bool, bool) {
    let Some(line) = type_line else {
        return (false, false);
    };
    let land = line.split("//").any(|face| {
        split_type_line(Some(face))
            .0
            .split(',')
            .any(|t| t == "Land")
    });
    let creature = split_type_line(Some(line))
        .0
        .split(',')
        .any(|t| t == "Creature");
    (land, creature)
}

/// The card types [`card_types`] reads, each a bit (in this order).
pub(super) const CARD_TYPES: [&str; 8] = [
    "Creature",
    "Instant",
    "Sorcery",
    "Artifact",
    "Enchantment",
    "Planeswalker",
    "Land",
    "Battle",
];

/// The front face's card types as bits over [`CARD_TYPES`] (an artifact creature is both).
pub(super) fn card_types(type_line: Option<&str>) -> u8 {
    let (types, _, _) = split_type_line(type_line);
    types
        .split(',')
        .filter_map(|t| CARD_TYPES.iter().position(|known| *known == t))
        .fold(0, |bits, i| bits | (1 << i))
}

/// A power/toughness that is a plain integer (`"3"`, `"-1"`); `None` for `*`, `1+*`, `X`, `∞`,
/// `1.5` or nothing.
pub(super) fn integer_stat(value: Option<&str>) -> Option<i32> {
    let value = value?.trim();
    if value.is_empty()
        || !value
            .trim_start_matches(['-', '+'])
            .bytes()
            .all(|b| b.is_ascii_digit())
    {
        return None;
    }
    value.parse().ok()
}

/// The rules text's length in characters: every face's text (stored joined by `\n//\n`), the
/// separators not counted. No text is 0.
pub(super) fn rules_text_chars(text: Option<&str>) -> u32 {
    text.map_or(0, |t| {
        t.split("\n//\n")
            .map(|face| face.chars().count() as u32)
            .sum()
    })
}

/// The front face's name (`"Fire // Ice"` → `"Fire"`): what a reader calls the card.
pub(super) fn front_name(name: &str) -> &str {
    name.split(" // ").next().unwrap_or(name).trim()
}

/// The stored comma-joined keywords, trimmed, empty entries and repeats dropped.
pub(super) fn keyword_list(keywords: Option<&str>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for keyword in keywords.unwrap_or_default().split(',').map(str::trim) {
        if !keyword.is_empty() && !out.iter().any(|k| k == keyword) {
            out.push(keyword.to_string());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buckets_read_colors_else_the_front_face_cost() {
        assert_eq!(bucket(Some("G"), None, None), Bucket::Green);
        assert_eq!(bucket(Some("W,U"), None, None), Bucket::Multicolor);
        assert_eq!(bucket(None, None, Some("{3}")), Bucket::Colorless);
        let faces = r#"[{"name":"Day","mana_cost":"{2}{R}"},{"name":"Night","mana_cost":""}]"#;
        let cost = mana_cost(None, Some(faces));
        assert_eq!(cost.as_deref(), Some("{2}{R}"));
        assert_eq!(bucket(None, Some(faces), cost.as_deref()), Bucket::Red);
        assert_eq!(
            mana_cost(Some("{1}{U}"), Some(faces)).as_deref(),
            Some("{1}{U}")
        );
        assert_eq!(mana_cost(None, Some("not json")), None);
    }

    #[test]
    fn mana_value_reads_a_cost() {
        assert_eq!(mana_value_of(Some("{1}")), Some(1.0));
        assert_eq!(mana_value_of(Some("{X}{2}{G}{G}")), Some(4.0));
        assert_eq!(mana_value_of(Some("{2/W}{2/W}{B/P}")), Some(5.0));
        assert_eq!(mana_value_of(Some("{HW}")), Some(0.5));
        assert_eq!(mana_value_of(Some("{15}")), Some(15.0));
        assert_eq!(mana_value_of(Some("")), None);
        assert_eq!(mana_value_of(None), None);
    }

    #[test]
    fn pips_count_colored_symbols_once_each() {
        assert_eq!(colored_pips(Some("{G}{G}{G}{G}{G}{G}{G}{G}")), 8);
        assert_eq!(colored_pips(Some("{2}{W/U}{B/P}{2/R}{X}{C}")), 3);
        assert_eq!(colored_pips(Some("{R} // {U}")), 2);
        assert_eq!(colored_pips(None), 0);
    }

    #[test]
    fn land_is_any_face_creature_is_the_front() {
        assert_eq!(
            land_and_creature(Some("Basic Land — Forest")),
            (true, false)
        );
        assert_eq!(
            land_and_creature(Some("Artifact Creature — Golem")),
            (false, true)
        );
        assert_eq!(
            land_and_creature(Some("Sorcery // Land")),
            (true, false),
            "a modal double-faced spell with a land back"
        );
        assert_eq!(
            land_and_creature(Some("Enchantment // Creature — Human")),
            (false, false)
        );
        assert_eq!(
            land_and_creature(Some("Land Creature — Forest Dryad")),
            (true, true)
        );
        assert_eq!(land_and_creature(None), (false, false));
    }

    #[test]
    fn card_types_read_the_front_face() {
        assert_eq!(card_types(Some("Artifact Creature — Golem")), 0b1001);
        assert_eq!(card_types(Some("Legendary Planeswalker — Jace")), 1 << 5);
        assert_eq!(
            card_types(Some("Sorcery // Land")),
            1 << 2,
            "front face only"
        );
        assert_eq!(card_types(Some("Kindred Instant — Elf")), 1 << 1);
        assert_eq!(card_types(None), 0);
    }

    #[test]
    fn only_plain_integers_are_stats() {
        assert_eq!(integer_stat(Some("3")), Some(3));
        assert_eq!(integer_stat(Some("-1")), Some(-1));
        assert_eq!(integer_stat(Some("15")), Some(15));
        for skipped in ["*", "1+*", "X", "∞", "1.5", "", "*²"] {
            assert_eq!(integer_stat(Some(skipped)), None, "{skipped}");
        }
        assert_eq!(integer_stat(None), None);
    }

    #[test]
    fn text_length_spans_every_face_without_separators() {
        assert_eq!(rules_text_chars(Some("Flying")), 6);
        assert_eq!(rules_text_chars(Some("Flying\n//\nTrample")), 13);
        assert_eq!(rules_text_chars(Some("Déjà")), 4, "characters, not bytes");
        assert_eq!(rules_text_chars(None), 0);
    }

    #[test]
    fn names_and_keywords() {
        assert_eq!(front_name("Fire // Ice"), "Fire");
        assert_eq!(front_name("Llanowar Elves"), "Llanowar Elves");
        assert_eq!(
            keyword_list(Some("Flying, Trample,,Flying")),
            vec!["Flying".to_string(), "Trample".to_string()]
        );
        assert!(keyword_list(None).is_empty());
    }
}
