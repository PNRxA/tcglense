//! The working 1-bit image and its packing into the wire raster — the Rust port of the pure
//! half of `web/src/lib/printer/raster.ts`.

use crate::printers::raster::{BYTES_PER_ROW, WIDTH_DOTS};

/// One byte per pixel, `1` = black. Composing two bitmaps by OR layers them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bitmap {
    pub width: usize,
    pub height: usize,
    pub bits: Vec<u8>,
}

impl Bitmap {
    pub fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            bits: vec![0; width * height],
        }
    }

    /// Layer `source` onto `self` at (`left`, `top`) — OR: any black wins.
    pub fn overlay(&mut self, source: &Bitmap, left: usize, top: usize) {
        for y in 0..source.height {
            let ty = y + top;
            if ty >= self.height {
                break;
            }
            for x in 0..source.width {
                let tx = x + left;
                if tx >= self.width {
                    break;
                }
                if source.bits[y * source.width + x] != 0 {
                    self.bits[ty * self.width + tx] = 1;
                }
            }
        }
    }

    /// Drop trailing all-white rows, keeping `margin` white rows below the last ink so the
    /// tear-off doesn't clip it. Never fewer than one row.
    pub fn trim_trailing_white_rows(mut self, margin: usize) -> Self {
        let last_ink = (0..self.height)
            .rev()
            .find(|y| self.bits[y * self.width..(y + 1) * self.width].contains(&1));
        let height = match last_ink {
            Some(y) => (y + 1 + margin).min(self.height),
            None => margin.min(self.height),
        }
        .max(1);
        self.bits.truncate(self.width * height);
        self.height = height;
        self
    }
}

/// Plain threshold of 0..255 luminance — text and line art stay crisp (dithering an
/// anti-aliased glyph edge turns it into fuzz). A dot burns at or below `threshold`.
pub fn threshold(luminance: &[f32], width: usize, height: usize, threshold: f32) -> Bitmap {
    Bitmap {
        width,
        height,
        bits: luminance
            .iter()
            .map(|lum| u8::from(*lum <= threshold))
            .collect(),
    }
}

/// Pack a [`WIDTH_DOTS`]-wide bitmap into the wire format: 48 bytes a row, the most
/// significant bit the leftmost pixel, 1 = black.
pub fn pack(bitmap: &Bitmap) -> Vec<u8> {
    debug_assert_eq!(bitmap.width, WIDTH_DOTS as usize);
    let mut bytes = vec![0u8; BYTES_PER_ROW * bitmap.height];
    for y in 0..bitmap.height {
        for x in 0..bitmap.width {
            if bitmap.bits[y * bitmap.width + x] != 0 {
                bytes[y * BYTES_PER_ROW + (x >> 3)] |= 0x80 >> (x & 7);
            }
        }
    }
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packing_is_msb_left_one_is_black() {
        let mut bitmap = Bitmap::new(384, 2);
        bitmap.bits[0] = 1;
        bitmap.bits[9] = 1;
        bitmap.bits[384 + 383] = 1;
        let bytes = pack(&bitmap);
        assert_eq!(bytes.len(), 96);
        assert_eq!(bytes[0], 0x80);
        assert_eq!(bytes[1], 0x40);
        assert_eq!(bytes[48 + 47], 0x01);
        assert_eq!(bytes.iter().filter(|b| **b != 0).count(), 3);
    }

    #[test]
    fn trailing_white_rows_are_trimmed_to_the_margin() {
        let mut bitmap = Bitmap::new(4, 10);
        bitmap.bits[4 * 3 + 1] = 1;
        assert_eq!(bitmap.clone().trim_trailing_white_rows(2).height, 6);
        assert_eq!(bitmap.clone().trim_trailing_white_rows(20).height, 10);
        assert_eq!(Bitmap::new(4, 10).trim_trailing_white_rows(0).height, 1);
    }

    #[test]
    fn overlay_ors_and_clips() {
        let mut target = Bitmap::new(3, 3);
        let mut source = Bitmap::new(2, 2);
        source.bits = vec![1, 0, 0, 1];
        target.overlay(&source, 2, 2);
        assert_eq!(target.bits, vec![0, 0, 0, 0, 0, 0, 0, 0, 1]);
    }
}
