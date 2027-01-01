//! A developer harness, not a test of behaviour: renders card rows described by JSON files
//! (plus local art crops) to PNGs, for eyeballing the layout while tuning it. Ignored by
//! default; run it with
//!
//! ```sh
//! PRINT_EXAMPLES_DIR=<dir of *.json + art> PRINT_EXAMPLES_OUT=<dir> \
//!   cargo test --bin tcglense-api render_print_examples -- --ignored
//! ```
//!
//! Each JSON file holds the fields [`super::content`] reads (`name`, `mana_cost`,
//! `type_line`, `oracle_text`, `power`, `toughness`, `loyalty`, `layout`, `set_code`,
//! `collector_number`, `rarity`, `image_normal`, `card_faces` in the stored-face shape) and
//! `art_files` — the art crop per slot, relative to the directory. The PNGs are the raster
//! at 2× (nearest neighbour), black on white.

use std::path::Path;

use super::{RenderedPrint, art::ArtImage, content::card_print_plan, render_card};
use crate::printers::raster::{BYTES_PER_ROW, WIDTH_DOTS};

/// The raster as a black-on-white PNG, scaled by `scale`.
pub(crate) fn raster_png(print: &RenderedPrint, scale: u32, path: &Path) {
    let (w, h) = (WIDTH_DOTS as u32, print.height as u32);
    let image = image::GrayImage::from_fn(w * scale, h * scale, |x, y| {
        let (x, y) = ((x / scale) as usize, (y / scale) as usize);
        let byte = print.raster[y * BYTES_PER_ROW + (x >> 3)];
        image::Luma([if byte & (0x80 >> (x & 7)) != 0 {
            0
        } else {
            255
        }])
    });
    image.save(path).expect("png written");
}

fn text(row: &serde_json::Value, key: &str) -> Option<String> {
    row.get(key)?.as_str().map(str::to_string)
}

#[test]
#[ignore = "developer harness: needs PRINT_EXAMPLES_DIR and PRINT_EXAMPLES_OUT"]
fn render_print_examples() {
    let (Ok(dir), Ok(out)) = (
        std::env::var("PRINT_EXAMPLES_DIR"),
        std::env::var("PRINT_EXAMPLES_OUT"),
    ) else {
        return;
    };
    let (dir, out) = (Path::new(&dir), Path::new(&out));
    std::fs::create_dir_all(out).expect("out dir");
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .expect("examples dir")
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .collect();
    entries.sort();
    for path in entries {
        let row: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).expect("json")).expect("json");
        let card = crate::entities::card::Model {
            name: text(&row, "name").unwrap_or_default(),
            mana_cost: text(&row, "mana_cost"),
            type_line: text(&row, "type_line"),
            oracle_text: text(&row, "oracle_text"),
            power: text(&row, "power"),
            toughness: text(&row, "toughness"),
            loyalty: text(&row, "loyalty"),
            layout: text(&row, "layout"),
            set_code: text(&row, "set_code").unwrap_or_default(),
            collector_number: text(&row, "collector_number").unwrap_or_default(),
            rarity: text(&row, "rarity"),
            image_normal: text(&row, "image_normal"),
            card_faces: row
                .get("card_faces")
                .filter(|v| !v.is_null())
                .map(|v| v.to_string()),
            ..crate::test_support::card_model(1)
        };
        let plan = card_print_plan(&card);
        let files: Vec<String> = row
            .get("art_files")
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|f| f.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let art: Vec<Option<ArtImage>> = (0..plan.art.len())
            .map(|slot| {
                let bytes = std::fs::read(dir.join(files.get(slot)?)).ok()?;
                ArtImage::decode(&bytes)
            })
            .collect();
        let stem = path
            .file_stem()
            .expect("stem")
            .to_string_lossy()
            .to_string();
        match render_card(&plan, &art) {
            Ok(print) => {
                raster_png(&print, 2, &out.join(format!("{stem}.png")));
                println!(
                    "{stem}: {} rows, {:?}, art {}/{}",
                    print.height,
                    print.preset,
                    print.art_slots - print.missing_art,
                    print.art_slots
                );
            }
            Err(too_long) => println!("{stem}: too long ({} rows)", too_long.0),
        }
    }
    let test = super::test_print::render_test_print("Desk printer", "2026-12-18 10:00 UTC");
    raster_png(&test, 2, &out.join("test-print.png"));
}

/// The slip twin of [`render_print_examples`]: every tabletop helper and two custom tokens
/// (`printers::slips`) to PNGs in `PRINT_SLIPS_OUT`, for eyeballing the wording and layout.
///
/// ```sh
/// PRINT_SLIPS_OUT=<dir> cargo test --bin tcglense-api render_slip_examples -- --ignored
/// ```
#[test]
#[ignore = "developer harness: needs PRINT_SLIPS_OUT"]
fn render_slip_examples() {
    use crate::printers::slips::{CustomSlipInput, HelperSlip, SlipSpec, custom_slip};

    let Ok(out) = std::env::var("PRINT_SLIPS_OUT") else {
        return;
    };
    let out = Path::new(&out);
    std::fs::create_dir_all(out).expect("out dir");
    let mut slips: Vec<(String, SlipSpec)> = HelperSlip::ALL
        .into_iter()
        .map(|helper| (helper.id().to_string(), SlipSpec::Helper(helper)))
        .collect();
    let sol_ring = custom_slip(CustomSlipInput {
        name: "Copy of Sol Ring",
        type_line: Some("Token Artifact"),
        text: Some("{T}: Add {C}{C}."),
        ..Default::default()
    })
    .expect("valid");
    let beast = custom_slip(CustomSlipInput {
        name: "Beast",
        type_line: Some("Token Creature — Beast"),
        text: Some("Trample (This creature can deal excess combat damage.)\nVigilance"),
        power: Some("3"),
        toughness: Some("3"),
        ..Default::default()
    })
    .expect("valid");
    slips.push(("custom-sol-ring".to_string(), SlipSpec::Custom(sol_ring)));
    slips.push(("custom-beast".to_string(), SlipSpec::Custom(beast)));
    for (stem, spec) in slips {
        match render_card(&spec.plan(), &[]) {
            Ok(print) => {
                raster_png(&print, 2, &out.join(format!("slip-{stem}.png")));
                println!("{stem}: {} rows, {:?}", print.height, print.preset);
            }
            Err(too_long) => println!("{stem}: too long ({} rows)", too_long.0),
        }
    }
}
