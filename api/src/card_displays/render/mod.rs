//! The card-display renderer: a decoded whole-card image and a [`Panel`] in, the panel's wire
//! raster out. Pure, synchronous CPU work — callers run it on the shared render pool
//! (`printers::print::on_render_pool`), holding no DB connection.
//!
//! The pipeline, one concern per file: [`fit`] the card on the upright canvas (contain,
//! centred, white around it) → luminance through the print's own decoder and resampler
//! ([`ArtImage`]) → the print's levels stretch with an e-paper tone → [`diffuse`] to the
//! panel's grey levels → [`rotate`] clockwise into the panel's native scan order → [`pack`]
//! into bytes.
//!
//! Levels are **darkness** throughout: 0 = white, the top level (1 or 3) = black — the wire's
//! own convention. Only the card's rectangle is diffused, so the letterbox is exactly white.

pub mod diffuse;
pub mod fit;
pub mod pack;
pub mod rotate;

use super::panel::Panel;
use crate::printers::render::{
    art::ArtImage,
    dither::{ToneOptions, apply_tone},
};

/// Bumped whenever the raster of the same card on the same panel can change: it is part of
/// every display's `version` (so each redraws on its next wake) and of the render memo's key.
pub const RENDER_VERSION: u32 = 1;

/// The print's levels stretch without its thermal corrections: e-ink pixels don't bleed the
/// way a burnt dot does, so no midtone lift, and only a touch of contrast for the small text.
const EPAPER_TONE: ToneOptions = ToneOptions {
    gamma: 1.0,
    contrast: 1.1,
    clip: 0.01,
};

/// Render `card` for `panel`: exactly [`Panel::size`] bytes.
pub fn render(card: &ArtImage, panel: Panel) -> Vec<u8> {
    let (canvas_w, canvas_h) = panel.upright();
    let (canvas_w, canvas_h) = (canvas_w as usize, canvas_h as usize);
    let rect = fit::contain(card.dimensions(), (canvas_w, canvas_h));
    let tone = apply_tone(&card.stretched(rect.width, rect.height), EPAPER_TONE);
    let levels = diffuse::floyd_steinberg(&tone, rect.width, rect.height, panel.bits);
    let mut upright = vec![0u8; canvas_w * canvas_h];
    for y in 0..rect.height {
        let to = (rect.top + y) * canvas_w + rect.left;
        let from = y * rect.width;
        upright[to..to + rect.width].copy_from_slice(&levels[from..from + rect.width]);
    }
    let native = rotate::clockwise(upright, canvas_w, canvas_h, panel.rotation);
    pack::pack(&native, panel)
}

#[cfg(test)]
mod tests {
    use image::{Rgba, RgbaImage};

    use super::*;

    /// A 2:1 image, black on its left half and white on its right.
    fn half_black() -> ArtImage {
        ArtImage::from_rgba(RgbaImage::from_fn(200, 100, |x, _| {
            if x < 100 {
                Rgba([0, 0, 0, 255])
            } else {
                Rgba([255, 255, 255, 255])
            }
        }))
        .expect("non-empty")
    }

    fn darkness(raster: &[u8], panel: Panel, x: usize, y: usize) -> u8 {
        let bits = panel.bits as usize;
        let byte = raster[y * panel.row_bytes() + x * bits / 8];
        let shift = 8 - bits - (x * bits) % 8;
        (byte >> shift) & ((1 << bits) - 1)
    }

    /// The black half ends up on the left upright, the top turned 90° clockwise, the right at
    /// 180° and the bottom at 270° — which pins clockwise against counter-clockwise.
    #[test]
    fn the_card_is_composed_upright_then_turned_clockwise() {
        for bits in [1, 2] {
            let black = (1u8 << bits) - 1;
            for (rotation, width, height, black_at, white_at) in [
                (0, 200, 100, (20, 50), (180, 50)),
                (90, 100, 200, (50, 20), (50, 180)),
                (180, 200, 100, (180, 50), (20, 50)),
                (270, 100, 200, (50, 180), (50, 20)),
            ] {
                let panel = Panel::new(width, height, bits, rotation).unwrap();
                let raster = render(&half_black(), panel);
                assert_eq!(raster.len(), panel.size());
                assert_eq!(
                    darkness(&raster, panel, black_at.0, black_at.1),
                    black,
                    "{rotation}° {bits}-bit"
                );
                assert_eq!(
                    darkness(&raster, panel, white_at.0, white_at.1),
                    0,
                    "{rotation}° {bits}-bit"
                );
            }
        }
    }

    #[test]
    fn the_letterbox_is_white_and_the_render_deterministic() {
        // A square black card on a 200 × 100 panel: 50 white columns either side.
        let card = ArtImage::from_rgba(RgbaImage::from_pixel(64, 64, Rgba([0, 0, 0, 255])))
            .expect("non-empty");
        let panel = Panel::new(200, 100, 1, 0).unwrap();
        let raster = render(&card, panel);
        for y in [0, 50, 99] {
            assert_eq!(darkness(&raster, panel, 49, y), 0);
            assert_eq!(darkness(&raster, panel, 50, y), 1);
            assert_eq!(darkness(&raster, panel, 149, y), 1);
            assert_eq!(darkness(&raster, panel, 150, y), 0);
        }
        assert_eq!(raster, render(&card, panel));
    }
}

/// Developer harness: `CARD_DISPLAY_IMAGE=card.jpg CARD_DISPLAY_OUT=dir cargo test
/// card_displays::render::examples -- --ignored` writes each panel's raster as a PNG to look at.
#[cfg(test)]
mod examples {
    use image::{GrayImage, Luma};

    use super::*;

    #[test]
    #[ignore = "developer harness; set CARD_DISPLAY_IMAGE and CARD_DISPLAY_OUT"]
    fn render_an_image_to_pngs() {
        let (Ok(source), Ok(out)) = (
            std::env::var("CARD_DISPLAY_IMAGE"),
            std::env::var("CARD_DISPLAY_OUT"),
        ) else {
            return;
        };
        let card = ArtImage::decode(&std::fs::read(source).expect("read")).expect("decode");
        for (width, height, bits, rotation) in
            [(480, 800, 1, 0), (480, 800, 2, 0), (800, 480, 1, 90)]
        {
            let panel = Panel::new(width, height, bits, rotation).unwrap();
            let raster = render(&card, panel);
            let top = (1u32 << bits) - 1;
            let png = GrayImage::from_fn(panel.width, panel.height, |x, y| {
                let bit = x as usize * panel.bits as usize;
                let byte = raster[y as usize * panel.row_bytes() + bit / 8];
                let level = u32::from(byte >> (8 - panel.bits as usize - bit % 8)) & top;
                Luma([(255 - level * 255 / top) as u8])
            });
            png.save(format!("{out}/{width}x{height}-{bits}bit-{rotation}.png"))
                .expect("save");
        }
    }
}
