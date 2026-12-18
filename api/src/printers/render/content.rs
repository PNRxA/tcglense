//! What of a card goes on paper — pure: a catalog `cards` row in, a print plan out. The Rust
//! port of `web/src/lib/printer/cardContent.ts` (which reads the same fields off the `Card`
//! DTO): name + cost, the art crop, type line, rules text, P/T or loyalty, and a
//! set · number · rarity footer; every face of a multi-faced card, in order. No flavour text.

use crate::{entities::card, handlers::shared::stored_faces};

/// Layouts whose faces carry their **own** images — the mirror of the SPA's
/// `SEPARATE_FACE_IMAGE_LAYOUTS` (`web/src/lib/cardFaces.ts`). Split / flip / adventure /
/// aftermath also have two faces but one image, printed once above the first face.
pub const SEPARATE_FACE_IMAGE_LAYOUTS: &[&str] = &[
    "transform",
    "modal_dfc",
    "double_faced_token",
    "reversible_card",
    "battle",
    "art_series",
];

/// One face as printed. `art` indexes [`PrintPlan::art`] (`None` = no art above it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrintFace {
    pub name: String,
    pub mana_cost: Option<String>,
    pub type_line: Option<String>,
    pub oracle_text: Option<String>,
    pub power: Option<String>,
    pub toughness: Option<String>,
    pub loyalty: Option<String>,
    pub art: Option<usize>,
}

/// An art crop to fetch: the card's (`face: None`) or one face's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArtSource {
    pub face: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrintPlan {
    pub faces: Vec<PrintFace>,
    pub art: Vec<ArtSource>,
    /// Set code, collector number, rarity initial.
    pub footer: String,
    /// The job title the queue shows (the card name, ≤ 100 characters).
    pub title: String,
}

fn rarity_initial(rarity: Option<&str>) -> Option<&'static str> {
    Some(match rarity? {
        "common" => "C",
        "uncommon" => "U",
        "rare" => "R",
        "mythic" => "M",
        "special" => "S",
        "bonus" => "B",
        _ => return None,
    })
}

fn non_empty(value: Option<&String>) -> Option<String> {
    value.filter(|v| !v.trim().is_empty()).cloned()
}

/// Build the print plan for a card row.
pub fn card_print_plan(card: &card::Model) -> PrintPlan {
    let faces_stored = stored_faces(card);
    // `has_image` exactly as the card DTO derives it.
    let has_image = card.image_normal.is_some()
        || card.image_small.is_some()
        || card.image_large.is_some()
        || faces_stored
            .iter()
            .any(|f| f.image_normal.is_some() || f.image_small.is_some());
    let separate = faces_stored.len() >= 2
        && SEPARATE_FACE_IMAGE_LAYOUTS.contains(&card.layout.as_deref().unwrap_or(""));
    let mut art = Vec::new();
    let faces = if faces_stored.len() >= 2 {
        faces_stored
            .iter()
            .enumerate()
            .map(|(index, face)| {
                let slot = if separate {
                    art.push(ArtSource { face: Some(index) });
                    Some(art.len() - 1)
                } else if index == 0 && has_image {
                    art.push(ArtSource { face: None });
                    Some(art.len() - 1)
                } else {
                    None
                };
                PrintFace {
                    name: non_empty(face.name.as_ref()).unwrap_or_else(|| card.name.clone()),
                    mana_cost: non_empty(face.mana_cost.as_ref()),
                    type_line: non_empty(face.type_line.as_ref()),
                    oracle_text: non_empty(face.oracle_text.as_ref()),
                    power: non_empty(face.power.as_ref()),
                    toughness: non_empty(face.toughness.as_ref()),
                    loyalty: non_empty(face.loyalty.as_ref()),
                    art: slot,
                }
            })
            .collect()
    } else {
        if has_image {
            art.push(ArtSource { face: None });
        }
        vec![PrintFace {
            name: card.name.clone(),
            mana_cost: non_empty(card.mana_cost.as_ref()),
            type_line: non_empty(card.type_line.as_ref()),
            oracle_text: non_empty(card.oracle_text.as_ref()),
            power: non_empty(card.power.as_ref()),
            toughness: non_empty(card.toughness.as_ref()),
            loyalty: non_empty(card.loyalty.as_ref()),
            art: has_image.then_some(0),
        }]
    };
    let mut footer = vec![
        card.set_code.to_uppercase(),
        format!("#{}", card.collector_number),
    ];
    if let Some(initial) = rarity_initial(card.rarity.as_deref()) {
        footer.push(initial.to_string());
    }
    PrintPlan {
        faces,
        art,
        footer: footer.join(" · "),
        title: card.name.chars().take(100).collect(),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A bare catalog row: only what the plan reads is set.
    pub(crate) fn card_row(name: &str) -> card::Model {
        card::Model {
            name: name.to_string(),
            ..crate::test_support::card_model(1)
        }
    }

    fn face(name: &str, image: bool) -> serde_json::Value {
        serde_json::json!({
            "name": name, "mana_cost": "{1}{U}", "type_line": "Creature — Human",
            "oracle_text": "Flying", "power": "1", "toughness": "1",
            "image_small": null, "image_large": null, "image_png": null,
            "image_normal": if image { Some("https://cards.scryfall.io/n.jpg") } else { None },
            "image_art_crop": if image { Some("https://cards.scryfall.io/a.jpg") } else { None },
        })
    }

    #[test]
    fn a_single_faced_card_is_one_face_with_its_art_and_a_footer() {
        let mut card = card_row("Llanowar Elves");
        card.set_code = "dom".into();
        card.collector_number = "168".into();
        card.rarity = Some("common".into());
        card.mana_cost = Some("{G}".into());
        card.type_line = Some("Creature — Elf Druid".into());
        card.oracle_text = Some("{T}: Add {G}.".into());
        card.power = Some("1".into());
        card.toughness = Some("1".into());
        card.loyalty = Some("  ".into());
        card.image_normal = Some("https://cards.scryfall.io/x.jpg".into());
        let plan = card_print_plan(&card);
        assert_eq!(plan.footer, "DOM · #168 · C");
        assert_eq!(plan.title, "Llanowar Elves");
        assert_eq!(plan.art, vec![ArtSource { face: None }]);
        assert_eq!(plan.faces.len(), 1);
        assert_eq!(plan.faces[0].art, Some(0));
        assert_eq!(plan.faces[0].loyalty, None);
        assert_eq!(plan.faces[0].mana_cost.as_deref(), Some("{G}"));
    }

    #[test]
    fn a_transform_card_prints_every_face_with_its_own_art() {
        let mut card = card_row("Delver of Secrets // Insectile Aberration");
        card.layout = Some("transform".into());
        card.card_faces = Some(
            serde_json::json!([
                face("Delver of Secrets", true),
                face("Insectile Aberration", true)
            ])
            .to_string(),
        );
        let plan = card_print_plan(&card);
        assert_eq!(plan.faces.len(), 2);
        assert_eq!(plan.faces[1].name, "Insectile Aberration");
        assert_eq!(
            plan.art,
            vec![ArtSource { face: Some(0) }, ArtSource { face: Some(1) }]
        );
        assert_eq!(plan.faces[1].art, Some(1));
        // A footer without a rarity drops it.
        assert_eq!(plan.footer, "TST · #1");
    }

    #[test]
    fn a_split_card_prints_one_image_above_its_first_face_and_none_without_images() {
        let mut card = card_row("Fire // Ice");
        card.layout = Some("split".into());
        card.image_normal = Some("https://cards.scryfall.io/x.jpg".into());
        card.card_faces =
            Some(serde_json::json!([face("Fire", false), face("Ice", false)]).to_string());
        let plan = card_print_plan(&card);
        assert_eq!(plan.art, vec![ArtSource { face: None }]);
        assert_eq!(plan.faces[0].art, Some(0));
        assert_eq!(plan.faces[1].art, None);

        card.image_normal = None;
        let plan = card_print_plan(&card);
        assert!(plan.art.is_empty());
        assert!(plan.faces.iter().all(|f| f.art.is_none()));
    }
}
