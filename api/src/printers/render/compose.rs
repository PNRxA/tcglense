//! Executing a [`Layout`]'s draw list: line work (text, symbols, rules, the P/T frame) is
//! painted anti-aliased onto a white luminance canvas and thresholded — so glyph edges stay
//! crisp — and each art box is dithered separately and OR-ed on top.

use ab_glyph::FontRef;

use super::{
    art::ArtImage,
    bitmap::{Bitmap, threshold},
    fonts::{FONTS, Fonts, symbol_glyph, symbol_text_font},
    layout::{Align, DrawOp, Layout},
    text::Measurer,
};
use crate::printers::raster::WIDTH_DOTS;

/// Luminance at or below which an anti-aliased line-work pixel burns: mid-grey, i.e. a pixel
/// at least half covered — strokes keep their weight without thickening (a thermal head's dot
/// gain spreads every burnt dot a little).
const TEXT_THRESHOLD: f32 = 128.0;

const BLACK: f32 = 0.0;
const WHITE: f32 = 255.0;

/// A white 0..255 luminance canvas the line work is painted on.
pub(super) struct Canvas {
    width: usize,
    height: usize,
    lum: Vec<f32>,
}

impl Canvas {
    pub(super) fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            lum: vec![WHITE; width * height],
        }
    }

    /// Source-over one pixel of `color` at `coverage` (0..1).
    fn blend(&mut self, x: i64, y: i64, coverage: f32, color: f32) {
        if x < 0 || y < 0 || x >= self.width as i64 || y >= self.height as i64 || coverage <= 0.0 {
            return;
        }
        let pixel = &mut self.lum[y as usize * self.width + x as usize];
        *pixel += (color - *pixel) * coverage.min(1.0);
    }

    /// An axis-aligned rectangle, each pixel covered by its exact overlap area.
    pub(super) fn fill_rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: f32) {
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let (x2, y2) = (x + w, y + h);
        for py in y.floor() as i64..y2.ceil() as i64 {
            let cover_y = (y2.min(py as f32 + 1.0) - y.max(py as f32)).max(0.0);
            for px in x.floor() as i64..x2.ceil() as i64 {
                let cover_x = (x2.min(px as f32 + 1.0) - x.max(px as f32)).max(0.0);
                self.blend(px, py, cover_x * cover_y, color);
            }
        }
    }

    /// A rounded rectangle (radius `r`; a circle when `w == h == 2r`), 4×4 supersampled.
    fn fill_round_rect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, color: f32) {
        let inside = |sx: f32, sy: f32| {
            if sx < x || sx > x + w || sy < y || sy > y + h {
                return false;
            }
            let cx = sx.clamp(x + r, (x + w - r).max(x + r));
            let cy = sy.clamp(y + r, (y + h - r).max(y + r));
            (sx - cx).powi(2) + (sy - cy).powi(2) <= r * r
        };
        for py in y.floor() as i64..(y + h).ceil() as i64 {
            for px in x.floor() as i64..(x + w).ceil() as i64 {
                let mut hits = 0u32;
                for sy in 0..4 {
                    for sx in 0..4 {
                        let fx = px as f32 + (sx as f32 + 0.5) / 4.0;
                        let fy = py as f32 + (sy as f32 + 0.5) / 4.0;
                        hits += u32::from(inside(fx, fy));
                    }
                }
                self.blend(px, py, hits as f32 / 16.0, color);
            }
        }
    }

    /// A run of text in `face` at an em of `size`, its baseline at `baseline`.
    pub(super) fn fill_text(
        &mut self,
        face: &FontRef<'static>,
        text: &str,
        size: f32,
        x: f32,
        baseline: f32,
        color: f32,
    ) {
        for glyph in Fonts::outline(face, text, size, x, baseline) {
            let bounds = glyph.px_bounds();
            let (left, top) = (bounds.min.x as i64, bounds.min.y as i64);
            glyph.draw(|gx, gy, coverage| {
                self.blend(left + i64::from(gx), top + i64::from(gy), coverage, color);
            });
        }
    }

    /// Threshold the painted line work into a 1-bit bitmap.
    pub(super) fn into_bitmap(self) -> Bitmap {
        threshold(&self.lum, self.width, self.height, TEXT_THRESHOLD)
    }
}

/// A black disc (or a pill for a text label wider than one) with the glyph — or the label —
/// knocked out in white, centred. The disc starts on a whole dot, so the same symbol prints
/// the same wherever it falls in a line.
fn draw_symbol(canvas: &mut Canvas, fonts: &Fonts, x: f32, cy: f32, size: f32, body: &str) {
    let x = x.round();
    let width = (fonts.symbol(body, size) - 2.0).max(size);
    let r = size / 2.0;
    canvas.fill_round_rect(x, cy - r, width, size, r, BLACK);
    let cx = x + width / 2.0;
    match symbol_glyph(body) {
        Some(glyph) => {
            let fit = fonts.fit_symbol(glyph, size);
            canvas.fill_text(
                fonts.mana(),
                &glyph.to_string(),
                fit.em,
                cx + fit.dx,
                cy + fit.baseline,
                WHITE,
            );
        }
        None => {
            let font = symbol_text_font(size);
            let face = fonts.face(font);
            let start = cx - Fonts::advance(face, body, font.size) / 2.0;
            let baseline = cy + Fonts::middle_offset(face, font.size);
            canvas.fill_text(face, body, font.size, start, baseline, WHITE);
        }
    }
}

fn draw_line_ops(canvas: &mut Canvas, fonts: &Fonts, ops: &[DrawOp]) {
    for op in ops {
        match op {
            DrawOp::Text {
                x,
                y,
                text,
                font,
                align,
            } => {
                let face = fonts.face(*font);
                let start = match align {
                    Align::Left => *x,
                    Align::Center => x - Fonts::advance(face, text, font.size) / 2.0,
                };
                canvas.fill_text(face, text, font.size, start, *y, BLACK);
            }
            DrawOp::Symbol { x, cy, size, body } => {
                draw_symbol(canvas, fonts, *x, *cy, *size, body)
            }
            DrawOp::Frame { x, y, w, h, line } => {
                canvas.fill_rect(*x, *y, *w, *line, BLACK);
                canvas.fill_rect(*x, y + h - line, *w, *line, BLACK);
                canvas.fill_rect(*x, *y, *line, *h, BLACK);
                canvas.fill_rect(x + w - line, *y, *line, *h, BLACK);
            }
            DrawOp::HLine {
                x1,
                x2,
                y,
                thickness,
                dash,
            } => {
                let (on, off) = dash.unwrap_or((x2 - x1, 0.0));
                let mut x = *x1;
                while x < *x2 {
                    canvas.fill_rect(x, *y, on.min(x2 - x), *thickness, BLACK);
                    x += on + off;
                }
            }
            DrawOp::Art { .. } => {}
        }
    }
}

/// Render a layout to a 1-bit bitmap: line work thresholded, art dithered, OR-composed. An
/// art slot with no image is left white (the layout already went text-only there).
pub fn render_layout(layout: &Layout, art: &[Option<ArtImage>]) -> Bitmap {
    let fonts = &*FONTS;
    let (width, height) = (WIDTH_DOTS as usize, layout.height.max(1));
    let mut canvas = Canvas::new(width, height);
    draw_line_ops(&mut canvas, fonts, &layout.ops);
    let mut out = canvas.into_bitmap();
    for op in &layout.ops {
        if let DrawOp::Art { slot, x, y, w, h } = op
            && let Some(Some(image)) = art.get(*slot)
        {
            let (w, h) = (*w as usize, *h as usize);
            out.overlay(&image.dithered(w, h), *x as usize, *y as usize);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rectangles_cover_by_area_and_discs_are_round() {
        let mut canvas = Canvas::new(10, 10);
        canvas.fill_rect(1.0, 1.0, 2.0, 1.5, BLACK);
        assert_eq!(canvas.lum[11], BLACK);
        assert_eq!(canvas.lum[21], 127.5);
        assert_eq!(canvas.lum[0], WHITE);
        let mut canvas = Canvas::new(10, 10);
        canvas.fill_round_rect(0.0, 0.0, 10.0, 10.0, 5.0, BLACK);
        assert_eq!(canvas.lum[55], BLACK);
        assert_eq!(canvas.lum[0], WHITE);
    }

    #[test]
    fn text_burns_ink_inside_its_line() {
        let mut canvas = Canvas::new(200, 40);
        let face = FONTS.face(super::super::text::FontSpec::new(28.0, 800));
        canvas.fill_text(face, "Bear", 28.0, 4.0, 30.0, BLACK);
        let bitmap = canvas.into_bitmap();
        let ink: usize = bitmap.bits.iter().map(|b| usize::from(*b)).sum();
        assert!(ink > 300, "{ink}");
        // Nothing above the cap height or past the word.
        assert!(bitmap.bits[..200 * 6].iter().all(|b| *b == 0));
        assert!((0..40).all(|y| bitmap.bits[y * 200 + 150] == 0));
    }
}
