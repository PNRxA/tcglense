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
