import { describe, expect, it } from 'vitest'
import {
  formatAverage,
  formatShare,
  humanise,
  methodNotes,
  niceScale,
  valuesOver,
  yearSpan,
  yearTicks,
} from '@/lib/almanac'
import { method, year } from './almanacFixtures'

// The shared almanac vocabulary, year axis and method footnote.

describe('wording', () => {
  it('humanises a server key', () => {
    expect(humanise('draft_innovation')).toBe('Draft innovation')
    expect(humanise('mana-rock')).toBe('Mana rock')
  })

  it('formats shares and averages, never printing a gap as zero', () => {
    expect(formatShare(0.257)).toBe('26%')
    expect(formatShare(0.001)).toBe('<1%')
    expect(formatShare(0)).toBe('0%')
    expect(formatShare(null)).toBe('—')
    expect(formatAverage(null)).toBe('—')
    expect(formatAverage(3.456)).toBe('3.46')
  })
})

describe('the year axis', () => {
  it('spans every year from first to last, a missing year a gap', () => {
    const years = [year(2019), year(2021)]
    expect(yearSpan(years)).toEqual([2019, 2020, 2021])
    expect(yearSpan([])).toEqual([])
    expect(valuesOver([2019, 2020, 2021], years, (y) => y.new_cards)).toEqual([8, null, 8])
  })

  it('thins the labels on a long span onto round years', () => {
    const span = Array.from({ length: 34 }, (_, i) => 1993 + i)
    expect(yearTicks([2024, 2025, 2026], 10)).toEqual([2024, 2025, 2026])
    expect(yearTicks(span, 8)).toEqual([1995, 2000, 2005, 2010, 2015, 2020, 2025])
    expect(yearTicks(span, 20)).toHaveLength(17)
  })

  it('rounds the axis top and its ticks', () => {
    expect(niceScale(95)).toEqual({ max: 100, ticks: [0, 25, 50, 75, 100] })
    expect(niceScale(2).max).toBe(2)
    expect(niceScale(0)).toEqual({ max: 1, ticks: [0, 1] })
  })
})

describe('methodNotes', () => {
  it('words every unit and every exclusion from the payload', () => {
    const notes = methodNotes(method)
    expect(notes.units[0]).toMatch(/^12,345 printings/)
    expect(notes.units[1]).toMatch(/^678 distinct cards/)
    expect(notes.excluded).toHaveLength(7)
    expect(notes.excluded).toContain('non-game layouts: token, art series (4)')
    expect(notes.excluded).toContain('printings not yet released on 2026-12-16 (7)')
  })
})
