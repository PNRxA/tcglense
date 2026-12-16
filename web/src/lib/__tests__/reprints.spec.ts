import { describe, expect, it } from 'vitest'
import {
  countOf,
  dayYear,
  formatDay,
  formatRatio,
  reprintsPath,
  sinceLabel,
  topOfLine,
  wholeYearsSince,
} from '../reprints'

const NOW = new Date(2026, 11, 16) // Dec 16, 2026, local

describe('reprints helpers', () => {
  it('builds the page path', () => {
    expect(reprintsPath('mtg')).toBe('/stats/mtg/reprints')
    expect(reprintsPath('a b')).toBe('/stats/a%20b/reprints')
  })

  it('counts whole years like a birthday', () => {
    expect(wholeYearsSince('2009-03-04', NOW)).toBe(17)
    expect(wholeYearsSince('2025-12-16', NOW)).toBe(1)
    expect(wholeYearsSince('2025-12-17', NOW)).toBe(0)
    expect(wholeYearsSince('2027-01-01', NOW)).toBe(-1)
    expect(wholeYearsSince(null, NOW)).toBeNull()
    expect(wholeYearsSince('garbage', NOW)).toBeNull()
  })

  it('words how long ago a printing was', () => {
    expect(sinceLabel('2009-03-04', NOW)).toBe('17 years ago')
    expect(sinceLabel('2025-12-01', NOW)).toBe('1 year ago')
    expect(sinceLabel('2025-06-01', NOW)).toBe('1 year ago')
    expect(sinceLabel('2026-12-16', NOW)).toBe('under a year ago')
    expect(sinceLabel('2027-02-01', NOW)).toBe('upcoming')
    expect(sinceLabel(undefined, NOW)).toBeNull()
  })

  it('formats days and years, keeping an unparsable value as-is', () => {
    expect(formatDay('2009-03-04')).toContain('2009')
    expect(formatDay('soon')).toBe('soon')
    expect(formatDay(null)).toBeNull()
    expect(dayYear('1993-08-05')).toBe('1993')
    expect(dayYear('nope')).toBeNull()
  })

  it('formats a ratio', () => {
    expect(formatRatio(2.46)).toBe('2.5×')
    expect(formatRatio(3)).toBe('3×')
    expect(formatRatio(123.7)).toBe('124×')
    expect(formatRatio(Number.NaN)).toBeNull()
    expect(formatRatio(0)).toBeNull()
  })

  it('counts nouns and capped lists against the exact total', () => {
    expect(countOf(1, 'card')).toBe('1 card')
    expect(countOf(1204, 'card')).toBe(`${(1204).toLocaleString()} cards`)
    expect(topOfLine(25, 1204, 'card')).toBe(`The top 25 of ${(1204).toLocaleString()} cards`)
    expect(topOfLine(3, 3, 'card')).toBe('All 3 cards')
    expect(topOfLine(1, 1, 'card')).toBe('1 card')
    expect(topOfLine(0, 0, 'card')).toBeNull()
  })
})
