//! The **one** thermal-print renderer: a catalog card (or a text-only slip,
//! [`crate::printers::slips`], or the test pattern) in, the 384-dot 1-bit wire raster
//! ([`crate::printers::raster`]) out. Every print door — the SPA's print
//! dialog and its live preview, the REST print route for API keys / OAuth apps, and the MCP
//! `print_card` tool — goes through it, so a card prints the same whichever way it was asked
//! for (`docs/tradeoffs.md` § Thermal printers).
//!
//! The print is not a shrunken card image (a whole card at 384 dots turns its rules text to
//! mush); it is the card re-set for a 48 mm strip. One concern per file:
//!
//! * [`content`] — what of a card goes on paper (faces, art slots, footer); pure.
//! * [`text`] — rich-text runs (symbols, reminder italics, loyalty costs) and the greedy
//!   word wrap over an injected [`text::Measurer`]; pure.
//! * [`layout`] — the presets and the draw list; regular → compact → [`layout::TooLong`],
//!   never a truncated print; pure.
//! * [`fonts`] — the embedded Inter + Mana fonts: measuring and outlining glyphs.
//! * [`compose`] — painting the draw list (anti-aliased, then thresholded) and OR-ing in the
//!   dithered art.
//! * [`art`] — decoding and fitting one art crop; [`dither`] — the tone curve + Atkinson.
//! * [`bitmap`] — the 1-bit working image, trimming and packing.
//! * [`test_print`] — the management page's calibration strip.
//!
//! Everything here is synchronous CPU work: callers run it on the blocking pool
//! (`tokio::task::spawn_blocking`), holding no DB connection.

pub mod art;
pub mod bitmap;
pub mod compose;
pub mod content;
pub mod dither;
#[cfg(test)]
mod examples;
pub mod fonts;
pub mod layout;
pub mod test_print;
pub mod text;

use self::{
    art::ArtImage,
    bitmap::{Bitmap, pack},
    content::PrintPlan,
    layout::{PresetName, TooLong, fit_card_layout},
};

/// Bumped whenever the rendered output for the same card can change (layout numbers, fonts,
/// tone curve): it keys the preview memo.
pub const RENDER_VERSION: u32 = 1;

/// White rows kept under the last ink, so the tear-off doesn't clip the footer.
const BOTTOM_MARGIN: usize = 12;

/// A finished print: the packed wire raster and what went into it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderedPrint {
    /// `48 × height` bytes.
    pub raster: Vec<u8>,
    pub height: usize,
    /// The size step the card fit at (`None` for the test print).
    pub preset: Option<PresetName>,
    /// Art crops the plan wanted but that could not be fetched or decoded (printed
    /// text-only there).
    pub missing_art: usize,
    /// Art crops the plan wanted.
    pub art_slots: usize,
}

/// Trim and pack a composed bitmap.
fn finish(bitmap: Bitmap) -> (Vec<u8>, usize) {
    let trimmed = bitmap.trim_trailing_white_rows(BOTTOM_MARGIN);
    (pack(&trimmed), trimmed.height)
}

/// Render a card's plan with its art (one entry per [`PrintPlan::art`] slot, `None` where it
/// could not be had). [`TooLong`] when it won't fit one strip even at the compact size.
pub fn render_card(plan: &PrintPlan, art: &[Option<ArtImage>]) -> Result<RenderedPrint, TooLong> {
    let aspects: Vec<Option<f32>> = (0..plan.art.len())
        .map(|slot| art.get(slot).and_then(|a| a.as_ref()).map(ArtImage::aspect))
        .collect();
    let layout = fit_card_layout(plan, &*fonts::FONTS, &aspects)?;
    let (raster, height) = finish(compose::render_layout(&layout, art));
    Ok(RenderedPrint {
        raster,
        height,
        preset: Some(layout.preset),
        missing_art: aspects.iter().filter(|a| a.is_none()).count(),
        art_slots: plan.art.len(),
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::content::{card_print_plan, tests::card_row};
    use super::*;
    use crate::printers::raster::{BYTES_PER_ROW, MAX_HEIGHT_DOTS};

    /// Unpack a raster into rows of `#`/`.` (for eyeballing a failure).
    pub(crate) fn ink_rows(raster: &[u8]) -> Vec<usize> {
        raster
            .chunks(BYTES_PER_ROW)
            .map(|row| row.iter().map(|b| b.count_ones() as usize).sum())
            .collect()
    }

    fn bear() -> crate::entities::card::Model {
        let mut card = card_row("Grizzly Bears");
        card.mana_cost = Some("{1}{G}".into());
        card.type_line = Some("Creature — Bear".into());
        card.oracle_text = Some("Trample (This creature can deal excess combat damage.)".into());
        card.power = Some("2".into());
        card.toughness = Some("2".into());
        card.rarity = Some("common".into());
        card
    }

    #[test]
    fn a_text_only_card_renders_deterministically_to_a_valid_raster() {
        let plan = card_print_plan(&bear());
        let first = render_card(&plan, &[]).expect("fits");
        let second = render_card(&plan, &[]).expect("fits");
        assert_eq!(first, second);
        assert_eq!(first.raster.len(), BYTES_PER_ROW * first.height);
        assert!(first.height > 100 && first.height < 400, "{}", first.height);
        assert_eq!(first.preset, Some(PresetName::Regular));
        assert_eq!((first.missing_art, first.art_slots), (0, 0));
        // The raster passes the queue's own validation.
        use base64::Engine;
        let b64 = base64::engine::general_purpose::STANDARD.encode(&first.raster);
        crate::printers::raster::decode(384, first.height as i32, &b64).expect("valid");
        // Trimmed: the footer's ink is within the last bottom margin's reach.
        let rows = ink_rows(&first.raster);
        assert!(
            rows[rows.len() - BOTTOM_MARGIN - 8..]
                .iter()
                .any(|n| *n > 0)
        );
        assert!(rows[0] == 0);
    }

    #[test]
    fn missing_art_prints_text_only_and_says_so() {
        let mut card = bear();
        card.image_normal = Some("https://cards.scryfall.io/x.jpg".into());
        let plan = card_print_plan(&card);
        let text_only = render_card(&plan, &[None]).expect("fits");
        assert_eq!((text_only.missing_art, text_only.art_slots), (1, 1));
        let art = ArtImage::from_rgba(image::RgbaImage::from_pixel(
            100,
            50,
            image::Rgba([90, 90, 90, 255]),
        ));
        let with_art = render_card(&plan, &[art]).expect("fits");
        assert_eq!(with_art.missing_art, 0);
        assert!(with_art.height > text_only.height + 150);
    }

    #[test]
    fn a_wall_of_text_is_refused_not_truncated() {
        let mut card = bear();
        card.oracle_text = Some("Whenever a creature dies, draw a card. ".repeat(250));
        let TooLong(rows) = render_card(&card_print_plan(&card), &[]).expect_err("too long");
        assert!(rows > MAX_HEIGHT_DOTS as usize);
    }
}
