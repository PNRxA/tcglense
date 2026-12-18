import type { Bitmap } from './raster'

// Dithering for card art on a 203 dpi thermal head.
//
// Why Atkinson rather than Floyd–Steinberg: Atkinson spreads only 6/8 of each pixel's
// quantisation error (to six neighbours), so highlights and shadows saturate to clean white /
// solid black instead of being peppered with isolated stray dots, and midtones come out as a
// coarser, higher-contrast texture. Thermal paper has strong dot gain — a burnt dot bleeds into
// its neighbours — so Floyd–Steinberg's full error diffusion, which faithfully preserves mean
// tone, prints visibly darker and muddier than on screen; Atkinson's "lost" quarter of the error
// lightens the result in exactly the direction the paper needs, and its sparser speckle survives
// the bleed. The tone curve below adds a further gamma lift for the same reason.

/** Tone shaping applied to luminance before dithering. */
export interface ToneOptions {
  /**
   * Midtone lift: output = input^(1/gamma) on 0..1 luminance. > 1 brightens midtones —
   * counteracting the dot gain that makes thermal prints run dark.
   */
  gamma: number
  /** Contrast around mid-grey after the levels stretch (1 = unchanged). */
  contrast: number
  /**
   * Fraction of pixels clipped at each end when auto-levelling (0 disables it). Card art is
   * often low-contrast (painterly, hazy backgrounds); stretching it to the full range first
   * gives the dither real blacks and whites to work with.
   */
  clip: number
}

/**
 * A modest brighten + contrast bump and a 1 % levels clip, judged on rendered previews; the
 * test print's ramp shows this curve on real paper, so it can be re-tuned against hardware.
 */
export const THERMAL_TONE: ToneOptions = { gamma: 1.35, contrast: 1.15, clip: 0.01 }

/** The `[low, high]` luminance (0..255) bounds that clip `clip` of the pixels at each end. */
export function levelBounds(luminance: ArrayLike<number>, clip: number): [number, number] {
  const histogram = new Uint32Array(256)
  for (let i = 0; i < luminance.length; i++) {
    const value = Math.max(0, Math.min(255, Math.round(luminance[i] ?? 0)))
    histogram[value] = (histogram[value] ?? 0) + 1
  }
  const cut = luminance.length * clip
  let low = 0
  let seen = 0
  while (low < 255 && seen + (histogram[low] ?? 0) <= cut) seen += histogram[low++] ?? 0
  let high = 255
  seen = 0
  while (high > low && seen + (histogram[high] ?? 0) <= cut) seen += histogram[high--] ?? 0
  return [low, high]
}

/**
 * The narrowest levels range worth stretching. A near-uniform crop (mostly-white art, a flat
 * fill) puts both clip bounds on one level; stretching that would map it to black, so below
 * this span the levels step is skipped and the art keeps its own tones.
 */
export const MIN_LEVELS_SPAN = 32

/**
 * Shape 0..255 luminance into 0..1 tone (1 = white) for the ditherer: levels stretch, then
 * contrast, then gamma lift. Pure; returns a new array.
 */
export function applyTone(luminance: ArrayLike<number>, tone: ToneOptions): Float32Array {
  const out = new Float32Array(luminance.length)
  let [low, high] = tone.clip > 0 ? levelBounds(luminance, tone.clip) : [0, 255]
  if (high - low < MIN_LEVELS_SPAN) [low, high] = [0, 255]
  const span = high - low
  for (let i = 0; i < out.length; i++) {
    let v = ((luminance[i] ?? 255) - low) / span
    v = (v - 0.5) * tone.contrast + 0.5
    v = Math.max(0, Math.min(1, v))
    out[i] = Math.pow(v, 1 / tone.gamma)
  }
  return out
}

/**
 * Atkinson error diffusion over 0..1 tone (1 = white). Returns a bitmap with 1 = black.
 * Neighbours (each 1/8 of the error): x+1, x+2 on this row; x−1, x, x+1 below; x two below.
 */
export function atkinsonDither(tone: ArrayLike<number>, width: number, height: number): Bitmap {
  const buffer = Float32Array.from(tone)
  const bits = new Uint8Array(width * height)
  const spread = (x: number, y: number, amount: number) => {
    if (x < 0 || x >= width || y >= height) return
    const i = y * width + x
    buffer[i] = (buffer[i] ?? 0) + amount
  }
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      const i = y * width + x
      const old = buffer[i] ?? 1
      const white = old >= 0.5
      bits[i] = white ? 0 : 1
      const share = (old - (white ? 1 : 0)) / 8
      if (share === 0) continue
      spread(x + 1, y, share)
      spread(x + 2, y, share)
      spread(x - 1, y + 1, share)
      spread(x, y + 1, share)
      spread(x + 1, y + 1, share)
      spread(x, y + 2, share)
    }
  }
  return { width, height, bits }
}

/** Luminance (0..255) → tone-shaped, Atkinson-dithered bitmap: the art pipeline in one call. */
export function ditherLuminance(
  luminance: ArrayLike<number>,
  width: number,
  height: number,
  tone: ToneOptions = THERMAL_TONE,
): Bitmap {
  return atkinsonDither(applyTone(luminance, tone), width, height)
}
