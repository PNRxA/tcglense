import { describe, expect, it } from 'vitest'
import { applyTone, atkinsonDither, ditherLuminance, levelBounds } from '../dither'

const NEUTRAL = { gamma: 1, contrast: 1, clip: 0 }

function blackShare(bits: Uint8Array) {
  return bits.reduce((sum, b) => sum + b, 0) / bits.length
}

describe('applyTone', () => {
  it('maps 0..255 to 0..1 unchanged with a neutral curve', () => {
    expect(Array.from(applyTone([0, 255], NEUTRAL))).toEqual([0, 1])
  })

  it('lifts midtones with gamma > 1 (thermal prints run dark)', () => {
    const [mid] = applyTone([128], { gamma: 1.5, contrast: 1, clip: 0 })
    expect(mid).toBeGreaterThan(128 / 255)
  })

  it('stretches a low-contrast image to the full range', () => {
    // One outlier at each end (1 % of 100 pixels) is clipped; the body spans 100..150.
    const lum = [0, 255, ...Array(49).fill(100), ...Array(49).fill(150)]
    expect(levelBounds(lum, 0.01)).toEqual([100, 150])
    const toned = applyTone(lum, { gamma: 1, contrast: 1, clip: 0.01 })
    expect(Math.min(...toned)).toBe(0)
    expect(Math.max(...toned)).toBe(1)
  })
})

describe('applyTone on near-uniform art', () => {
  // When ≥ 99 % of pixels share a level, both clip bounds land on it; stretching a zero-width
  // range used to map the whole art box to solid black.
  it('keeps an all-white crop white', () => {
    const bits = ditherLuminance(
      Array.from({ length: 64 * 64 }, () => 255),
      64,
      64,
    ).bits
    expect(blackShare(bits)).toBe(0)
  })

  it('keeps a 99.5 %-white crop almost white', () => {
    const lum = Array.from({ length: 1000 }, () => 255)
    for (let i = 0; i < 5; i++) lum[i * 200] = 0
    expect(blackShare(ditherLuminance(lum, 40, 25).bits)).toBeLessThan(0.02)
  })

  it('does not print a uniform mid-grey as solid black', () => {
    const share = blackShare(
      ditherLuminance(
        Array.from({ length: 64 * 64 }, () => 128),
        64,
        64,
      ).bits,
    )
    expect(share).toBeGreaterThan(0.05)
    expect(share).toBeLessThan(0.7)
  })
})

describe('atkinsonDither', () => {
  it('keeps pure white white and pure black black', () => {
    expect(blackShare(atkinsonDither(new Float32Array(64).fill(1), 8, 8).bits)).toBe(0)
    expect(blackShare(atkinsonDither(new Float32Array(64), 8, 8).bits)).toBe(1)
  })

  it('renders mid-grey as a mixed pattern near half coverage', () => {
    const share = blackShare(atkinsonDither(new Float32Array(64 * 64).fill(0.5), 64, 64).bits)
    expect(share).toBeGreaterThan(0.3)
    expect(share).toBeLessThan(0.7)
  })

  it('prints a darker grey with more black dots than a lighter one', () => {
    const dark = blackShare(atkinsonDither(new Float32Array(1024).fill(0.3), 32, 32).bits)
    const light = blackShare(atkinsonDither(new Float32Array(1024).fill(0.7), 32, 32).bits)
    expect(dark).toBeGreaterThan(light)
  })

  it('is deterministic', () => {
    const lum = Array.from({ length: 400 }, (_, i) => (i * 37) % 256)
    expect(ditherLuminance(lum, 20, 20).bits).toEqual(ditherLuminance(lum, 20, 20).bits)
  })
})
