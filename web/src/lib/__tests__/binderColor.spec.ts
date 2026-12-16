import { describe, expect, it } from 'vitest'
import {
  BINDER_COLOR_PRESETS,
  DARK_INK,
  DEFAULT_BINDER_COLOR,
  LIGHT_INK,
  binderCoverStyle,
  binderInk,
  contrastRatio,
  isBinderColor,
  normalizeBinderColor,
  shadeColor,
} from '@/lib/binderColor'

// The cover colour is user data, so everything drawn on it takes an ink derived from it. What's
// pinned: the ink is whichever of the two reads better (WCAG ratio), it clears AA-large on
// every preset, an unparseable colour falls back to the server's default, and the spine shade.
describe('binderColor', () => {
  it('validates and normalises #rrggbb', () => {
    expect(isBinderColor('#A1b2C3')).toBe(true)
    expect(isBinderColor('#abc')).toBe(false)
    expect(isBinderColor('red')).toBe(false)
    expect(normalizeBinderColor('#A1B2C3')).toBe('#a1b2c3')
    expect(normalizeBinderColor('nope')).toBe(DEFAULT_BINDER_COLOR)
    expect(normalizeBinderColor(null)).toBe(DEFAULT_BINDER_COLOR)
  })

  it('picks light ink on dark covers and dark ink on light ones', () => {
    expect(binderInk('#000000')).toBe(LIGHT_INK)
    expect(binderInk('#1f2937')).toBe(LIGHT_INK)
    expect(binderInk('#ffffff')).toBe(DARK_INK)
    expect(binderInk('#f5f5f4')).toBe(DARK_INK)
    expect(binderInk('#facc15')).toBe(DARK_INK)
  })

  it('keeps every preset readable (≥ 3:1, AA for large text)', () => {
    for (const preset of BINDER_COLOR_PRESETS) {
      expect(contrastRatio(preset.value, binderInk(preset.value))).toBeGreaterThanOrEqual(3)
    }
  })

  it('computes the WCAG ratio symmetrically', () => {
    expect(contrastRatio('#000000', '#ffffff')).toBeCloseTo(21, 5)
    expect(contrastRatio('#ffffff', '#000000')).toBeCloseTo(21, 5)
    expect(contrastRatio('#777777', '#777777')).toBe(1)
  })

  it('shades toward black or white', () => {
    expect(shadeColor('#ffffff', 1)).toBe('#000000')
    expect(shadeColor('#000000', -1)).toBe('#ffffff')
    expect(shadeColor('#808080', 0)).toBe('#808080')
    expect(shadeColor('#646464', 0.5)).toBe('#323232')
  })

  it('builds the cover style from the colour', () => {
    expect(binderCoverStyle('#FFFFFF')).toEqual({
      backgroundColor: '#ffffff',
      color: DARK_INK,
      '--binder-spine': '#b3b3b3',
    })
  })
})
