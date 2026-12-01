import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import { formatReleaseLabel } from '../releaseDate'

describe('formatReleaseLabel', () => {
  beforeEach(() => {
    // Pin "now" so future/past is deterministic.
    vi.useFakeTimers()
    vi.setSystemTime(new Date('2026-07-20T12:00:00Z'))
  })
  afterEach(() => {
    vi.useRealTimers()
  })

  it('reads "Releases …" for a future date and "Released …" for a past one', () => {
    const future = formatReleaseLabel('2026-08-01')
    expect(future?.upcoming).toBe(true)
    expect(future?.label.startsWith('Releases ')).toBe(true)

    const past = formatReleaseLabel('2020-01-01')
    expect(past?.upcoming).toBe(false)
    expect(past?.label.startsWith('Released ')).toBe(true)
  })

  it('honours the month style option', () => {
    expect(formatReleaseLabel('2026-08-01', 'long')?.label).toContain('August')
    expect(formatReleaseLabel('2026-08-01', 'short')?.label).toContain('Aug')
  })

  it('renders the exact calendar day for a date-only value (no UTC-parse off-by-one)', () => {
    // Parsed as local midnight, so the displayed day matches the stored date regardless of the
    // viewer's timezone — a card dated Aug 1 never shows "July 31".
    expect(formatReleaseLabel('2026-08-01', 'long')?.label).toBe('Releases August 1, 2026')
  })

  it('moves only the tense to an `upcomingUntil` instant, never the displayed day', () => {
    // A sale day already past local midnight but before the sale start still reads "Releases".
    const before = formatReleaseLabel('2026-07-20', 'long', {
      upcomingUntil: '2026-07-20T16:00:00Z',
    })
    expect(before).toEqual({ label: 'Releases July 20, 2026', upcoming: true })
    const after = formatReleaseLabel('2026-07-20', 'long', {
      upcomingUntil: '2026-07-20T16:00:00Z',
      now: Date.parse('2026-07-20T16:00:00Z'),
    })
    expect(after).toEqual({ label: 'Released July 20, 2026', upcoming: false })
    // An absent or unparseable instant falls back to the date compare.
    expect(formatReleaseLabel('2026-08-01', 'long', { upcomingUntil: null })?.upcoming).toBe(true)
    expect(formatReleaseLabel('2026-08-01', 'long', { upcomingUntil: 'nope' })?.upcoming).toBe(true)
  })

  it('returns null for a missing or unparseable date', () => {
    expect(formatReleaseLabel(null)).toBeNull()
    expect(formatReleaseLabel(undefined)).toBeNull()
    expect(formatReleaseLabel('')).toBeNull()
    expect(formatReleaseLabel('not-a-date')).toBeNull()
  })
})
