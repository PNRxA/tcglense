//! The management page's test print: a millimetre ruler across the full printable width (all
//! 384 dots burn, nothing clipped), a grey ramp through the art ditherer (to judge the tone
//! curve on this paper), a fine checkerboard (head alignment / dot gain) and a few lines of
//! text at the card layout's sizes.

use super::{
    RenderedPrint,
    bitmap::Bitmap,
    compose::Canvas,
    dither::{THERMAL_TONE, ToneOptions, apply_tone, atkinson},
    finish,
    fonts::{FONTS, Fonts},
    text::{FontSpec, RichRun, wrap_rich},
};
use crate::printers::raster::WIDTH_DOTS;

const W: usize = WIDTH_DOTS as usize;
/// Dots per millimetre at 203 dpi (a 384-dot line is 48 mm).
const DOTS_PER_MM: f32 = WIDTH_DOTS as f32 / 48.0;

/// A ruler strip: a tick every millimetre, longer every 5 mm, longest every 10 mm, on a
/// baseline.
pub fn ruler(height: usize) -> Bitmap {
    let mut bitmap = Bitmap::new(W, height);
    for mm in 0..=48u32 {
        let x = ((mm as f32 * DOTS_PER_MM).round() as usize).min(W - 2);
        let length = if mm % 10 == 0 {
            height
        } else if mm % 5 == 0 {
            (height as f32 * 0.65).round() as usize
        } else {
            height / 3
        };
        for y in 0..length {
            for dx in 0..2 {
                bitmap.bits[y * W + (x + dx).min(W - 1)] = 1;
            }
        }
    }
    for x in 0..W {
        bitmap.bits[(height - 1) * W + x] = 1;
    }
    bitmap
}

/// A left-to-right black→white ramp, dithered exactly like card art (no levels clip: the
/// ramp must show the tone curve, not get stretched by it).
pub fn ramp(height: usize) -> Bitmap {
    let luminance: Vec<f32> = (0..W * height)
        .map(|i| (i % W) as f32 / (W - 1) as f32 * 255.0)
        .collect();
    let tone = ToneOptions {
        clip: 0.0,
        ..THERMAL_TONE
    };
    atkinson(&apply_tone(&luminance, tone), W, height)
}

/// Checkerboard blocks of 1, 2 and 4 dots side by side.
pub fn checker(height: usize) -> Bitmap {
    let mut bitmap = Bitmap::new(W, height);
    for y in 0..height {
        for x in 0..W {
            let cell = if x < W / 3 {
                1
            } else if x < 2 * W / 3 {
                2
            } else {
                4
            };
            if (x / cell + y / cell) % 2 == 0 {
                bitmap.bits[y * W + x] = 1;
            }
        }
    }
    bitmap
}

#[derive(Clone, Copy)]
enum At {
    Left,
    Center,
    Right,
}

struct Strip {
    canvas: Canvas,
    overlays: Vec<(usize, Bitmap)>,
    y: f32,
}

impl Strip {
    fn draw(&mut self, text: &str, font: FontSpec, x: f32, baseline: f32, at: At) {
        let face = FONTS.face(font);
        let width = Fonts::advance(face, text, font.size);
        let start = match at {
            At::Left => x,
            At::Center => x - width / 2.0,
            At::Right => x - width,
        };
        self.canvas
            .fill_text(face, text, font.size, start, baseline, 0.0);
    }

    fn text(&mut self, value: &str, font: FontSpec, at: At) {
        let lh = (font.size * 1.25).round();
        for line in wrap_rich(&[RichRun::text(value)], W as f32 - 12.0, font, &*FONTS) {
            let text: String = line
                .runs
                .iter()
                .filter_map(|p| match &p.run {
                    RichRun::Text { text, .. } => Some(text.as_str()),
                    RichRun::Symbol { .. } => None,
                })
                .collect();
            let x = match at {
                At::Center => W as f32 / 2.0,
                _ => 6.0,
            };
            let baseline = self.y + (lh / 2.0 + font.size * 0.36).round();
            self.draw(&text, font, x, baseline, at);
            self.y += lh;
        }
    }

    fn bitmap(&mut self, bitmap: Bitmap) {
        let height = bitmap.height;
        self.overlays.push((self.y as usize, bitmap));
        self.y += height as f32;
    }
}

/// Render the test print for a printer called `printer_name`, stamped `when`.
pub fn render_test_print(printer_name: &str, when: &str) -> RenderedPrint {
    // Tall enough for everything below; trimmed to the ink.
    let mut strip = Strip {
        canvas: Canvas::new(W, 600),
        overlays: Vec::new(),
        y: 4.0,
    };
    strip.text("TCGLense test print", FontSpec::new(28.0, 800), At::Center);
    strip.text(printer_name, FontSpec::new(21.0, 700), At::Center);
    strip.text(when, FontSpec::new(16.0, 600), At::Center);
    strip.y += 8.0;
    strip.bitmap(ruler(28));
    let label = FontSpec::new(15.0, 700);
    let label_y = strip.y + 16.0;
    strip.draw("0", label, 0.0, label_y, At::Left);
    strip.draw("24 mm", label, W as f32 / 2.0, label_y, At::Center);
    strip.draw("48", label, W as f32, label_y, At::Right);
    strip.y += 26.0;
    strip.bitmap(ramp(40));
    strip.y += 6.0;
    strip.bitmap(checker(24));
    strip.y += 8.0;
    strip.text(
        "Rules text at print size: Flying, vigilance. Whenever this creature attacks, draw a card.",
        FontSpec::new(21.0, 500),
        At::Left,
    );
    strip.text(
        "(Reminder text is set in italic like this.)",
        FontSpec {
            italic: true,
            ..FontSpec::new(21.0, 500)
        },
        At::Left,
    );
    strip.y += 6.0;
    let top = strip.y;
    for (x, y, w, h) in [
        (0.0, top, W as f32, 2.0),
        (0.0, top + 28.0, W as f32, 2.0),
        (0.0, top, 2.0, 30.0),
        (W as f32 - 2.0, top, 2.0, 30.0),
    ] {
        strip.canvas.fill_rect(x, y, w, h, 0.0);
    }
    strip.draw(
        "edge to edge — 384 dots",
        FontSpec::new(16.0, 700),
        W as f32 / 2.0,
        top + 21.0,
        At::Center,
    );
    let Strip {
        canvas, overlays, ..
    } = strip;
    let mut out = canvas.into_bitmap();
    for (y, bitmap) in &overlays {
        out.overlay(bitmap, 0, *y);
    }
    let (raster, height) = finish(out);
    RenderedPrint {
        raster,
        height,
        preset: None,
        missing_art: 0,
        art_slots: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ruler_marks_both_edges_and_the_ramp_runs_dark_to_light() {
        let ruler = ruler(28);
        assert_eq!(ruler.bits[0], 1);
        assert_eq!(ruler.bits[W - 1], 1);
        let ramp = ramp(40);
        let column = |x: usize| (0..40).filter(|y| ramp.bits[y * W + x] == 1).count();
        assert!(column(2) > 35 && column(W - 3) < 5);
        assert_eq!(checker(4).bits[0], 1);
    }

    #[test]
    fn the_test_print_is_a_valid_deterministic_raster() {
        let a = render_test_print("Desk printer", "2026-12-18 10:00 UTC");
        assert_eq!(a, render_test_print("Desk printer", "2026-12-18 10:00 UTC"));
        assert_eq!(a.raster.len(), 48 * a.height);
        assert!(a.height > 250 && a.height < 600, "{}", a.height);
    }
}
