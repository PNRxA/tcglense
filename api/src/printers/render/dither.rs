//! Dithering for card art on a 203 dpi thermal head — the Rust port of
//! `web/src/lib/printer/dither.ts` (the same tone curve, the same Atkinson kernel; the why of
//! both is in that file's header and `docs/tradeoffs.md` § Thermal printers).

use super::bitmap::Bitmap;

/// Tone shaping applied to luminance before dithering.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ToneOptions {
    /// Midtone lift: `output = input^(1/gamma)` on 0..1 luminance (> 1 brightens).
    pub gamma: f32,
    /// Contrast around mid-grey after the levels stretch (1 = unchanged).
    pub contrast: f32,
    /// Fraction of pixels clipped at each end when auto-levelling (0 disables it).
    pub clip: f32,
}

/// The SPA's `THERMAL_TONE`.
pub const THERMAL_TONE: ToneOptions = ToneOptions {
    gamma: 1.35,
    contrast: 1.15,
    clip: 0.01,
};

/// The narrowest levels range worth stretching: below it (a near-uniform crop) the levels
/// step is skipped so a mostly-white crop is not stretched to black.
pub const MIN_LEVELS_SPAN: u8 = 32;

/// The `[low, high]` luminance (0..255) bounds that clip `clip` of the pixels at each end.
pub fn level_bounds(luminance: &[f32], clip: f32) -> (u8, u8) {
    let mut histogram = [0u32; 256];
    for value in luminance {
        histogram[value.round().clamp(0.0, 255.0) as usize] += 1;
    }
    let cut = luminance.len() as f32 * clip;
    let (mut low, mut seen) = (0usize, 0u32);
    while low < 255 && (seen + histogram[low]) as f32 <= cut {
        seen += histogram[low];
        low += 1;
    }
    let mut high = 255usize;
    seen = 0;
    while high > low && (seen + histogram[high]) as f32 <= cut {
        seen += histogram[high];
        high -= 1;
    }
    (low as u8, high as u8)
}

/// Shape 0..255 luminance into 0..1 tone (1 = white): levels stretch, contrast, gamma lift.
pub fn apply_tone(luminance: &[f32], tone: ToneOptions) -> Vec<f32> {
    let (mut low, mut high) = if tone.clip > 0.0 {
        level_bounds(luminance, tone.clip)
    } else {
        (0, 255)
    };
    if high - low < MIN_LEVELS_SPAN {
        (low, high) = (0, 255);
    }
    let span = f32::from(high - low);
    luminance
        .iter()
        .map(|lum| {
            let v = (lum - f32::from(low)) / span;
            let v = ((v - 0.5) * tone.contrast + 0.5).clamp(0.0, 1.0);
            v.powf(1.0 / tone.gamma)
        })
        .collect()
}

/// Atkinson error diffusion over 0..1 tone (1 = white) into a bitmap with 1 = black. Each of
/// six neighbours takes 1/8 of the error: x+1, x+2 on this row; x−1, x, x+1 below; x two below.
pub fn atkinson(tone: &[f32], width: usize, height: usize) -> Bitmap {
    let mut buffer = tone.to_vec();
    let mut out = Bitmap::new(width, height);
    for y in 0..height {
        for x in 0..width {
            let i = y * width + x;
            let old = buffer[i];
            let white = old >= 0.5;
            out.bits[i] = u8::from(!white);
            let share = (old - if white { 1.0 } else { 0.0 }) / 8.0;
            if share == 0.0 {
                continue;
            }
            for (dx, dy) in [(1i64, 0usize), (2, 0), (-1, 1), (0, 1), (1, 1), (0, 2)] {
                let nx = x as i64 + dx;
                let ny = y + dy;
                if nx < 0 || nx >= width as i64 || ny >= height {
                    continue;
                }
                buffer[ny * width + nx as usize] += share;
            }
        }
    }
    out
}

/// Luminance (0..255) → tone-shaped, Atkinson-dithered bitmap: the art pipeline in one call.
pub fn dither_luminance(luminance: &[f32], width: usize, height: usize) -> Bitmap {
    atkinson(&apply_tone(luminance, THERMAL_TONE), width, height)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_clip_the_tails() {
        let mut lum = vec![128.0f32; 98];
        lum.push(0.0);
        lum.push(255.0);
        assert_eq!(level_bounds(&lum, 0.01), (128, 128));
        assert_eq!(level_bounds(&lum, 0.0), (0, 255));
    }

    #[test]
    fn a_near_uniform_crop_keeps_its_own_tones_instead_of_going_black() {
        // Mostly-white art: both clip bounds land on 250, under the 32-level span guard.
        let lum = vec![250.0f32; 100];
        let tone = apply_tone(&lum, THERMAL_TONE);
        assert!(tone.iter().all(|v| *v > 0.9), "{:?}", &tone[..4]);
        let bits = dither_luminance(&lum, 10, 10);
        assert_eq!(bits.bits.iter().filter(|b| **b == 1).count(), 0);
    }

    #[test]
    fn solid_black_and_white_saturate_and_grey_is_a_texture() {
        assert!(atkinson(&[0.0; 16], 4, 4).bits.iter().all(|b| *b == 1));
        assert!(atkinson(&[1.0; 16], 4, 4).bits.iter().all(|b| *b == 0));
        let grey = atkinson(&[0.5; 64 * 64], 64, 64);
        let black = grey.bits.iter().filter(|b| **b == 1).count();
        assert!(black > 64 * 64 / 8 && black < 64 * 64 * 7 / 8, "{black}");
    }
}
