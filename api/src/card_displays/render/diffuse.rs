//! Floyd–Steinberg error diffusion to a panel's grey levels. Pure.
//!
//! Not the print's Atkinson (`printers::render::dither`): that one is binary, and it drops a
//! quarter of the error on purpose — right for a thermal head, wrong where a mid-grey should
//! stay the same mid-grey at 1 and at 2 bits.

/// 0..1 tone (1 = white) into darkness levels `0..=2^bits − 1` (0 = white).
pub fn floyd_steinberg(tone: &[f32], width: usize, height: usize, bits: u32) -> Vec<u8> {
    let top = ((1u32 << bits) - 1) as f32;
    let mut out = vec![0u8; width * height];
    // The error carried into this row and the next, one pixel of slack at each end.
    let mut here = vec![0f32; width + 2];
    let mut below = vec![0f32; width + 2];
    for y in 0..height {
        for x in 0..width {
            let i = y * width + x;
            let wanted = (1.0 - tone[i]) * top + here[x + 1];
            let level = wanted.round().clamp(0.0, top);
            out[i] = level as u8;
            let error = wanted - level;
            here[x + 2] += error * 7.0 / 16.0;
            below[x] += error * 3.0 / 16.0;
            below[x + 1] += error * 5.0 / 16.0;
            below[x + 2] += error / 16.0;
        }
        std::mem::swap(&mut here, &mut below);
        below.fill(0.0);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_levels_are_reproduced_without_noise() {
        for (bits, tones) in [
            (1, vec![1.0, 0.0]),
            (2, vec![1.0, 2.0 / 3.0, 1.0 / 3.0, 0.0]),
        ] {
            for (level, tone) in tones.into_iter().enumerate() {
                let out = floyd_steinberg(&[tone; 256], 16, 16, bits);
                assert!(
                    out.iter().all(|l| usize::from(*l) == level),
                    "{bits}-bit level {level}"
                );
            }
        }
    }

    #[test]
    fn a_flat_grey_keeps_its_average_at_either_depth() {
        for bits in [1u32, 2] {
            let top = f64::from((1u32 << bits) - 1);
            for tone in [0.2f32, 0.5, 0.8] {
                let out = floyd_steinberg(&[tone; 64 * 64], 64, 64, bits);
                let mean = out.iter().map(|l| f64::from(*l)).sum::<f64>() / (64.0 * 64.0) / top;
                assert!(
                    (mean - f64::from(1.0 - tone)).abs() < 0.03,
                    "{bits}-bit tone {tone}: {mean}"
                );
            }
        }
    }
}
