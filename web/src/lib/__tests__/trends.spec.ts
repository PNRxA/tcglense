import { describe, expect, it } from 'vitest'
import type { TrendStats } from '@/lib/api'
import {
  TREND_WINDOW_OPTIONS,
  asTrendWindow,
  breadthShares,
  bucketRows,
  comparisonLine,
  parseTrendsQuery,
  priceTierLabel,
  rarityLabel,
  statsChange,
  trendsPath,
  trendsQuery,
} from '@/lib/trends'
import { marketTrendsPath } from '@/lib/api'

function stats(overrides: Partial<TrendStats> = {}): TrendStats {
  return {
    priced: 10,
    up: 6,
    down: 3,
    unchanged: 1,
    total_prev: '100.00',
    total_now: '112.50',
    change_usd: '12.50',
    change_pct: 12.5,
    ...overrides,
  }
}

const formatUsd = (raw: string | null | undefined) => (raw == null ? null : `$${raw}`)

describe('trends paths', () => {
  it('builds the page and API paths, always sending both parameters', () => {
    expect(trendsPath('mtg')).toBe('/trends/mtg')
    expect(marketTrendsPath('mtg', 'week', 1)).toBe('/api/games/mtg/trends?window=week&min_price=1')
    expect(marketTrendsPath('mtg', 'three_year', 100)).toBe(
      '/api/games/mtg/trends?window=three_year&min_price=100',
    )
  })

  it('offers the collection windows minus all_time, in order', () => {
    expect(TREND_WINDOW_OPTIONS.map((opt) => opt.label)).toEqual([
      '1D',
      '7D',
      '30D',
      '1Y',
      '2Y',
      '3Y',
    ])
  })
})

describe('asTrendWindow', () => {
  it('accepts the six trend windows and nothing else', () => {
    for (const opt of TREND_WINDOW_OPTIONS) expect(asTrendWindow(opt.value)).toBe(opt.value)
    expect(asTrendWindow('all_time')).toBeNull()
    expect(asTrendWindow('fortnight')).toBeNull()
    expect(asTrendWindow(null)).toBeNull()
    expect(asTrendWindow(undefined)).toBeNull()
  })
})

describe('parseTrendsQuery / trendsQuery', () => {
  it('defaults every missing or malformed param', () => {
    expect(parseTrendsQuery({})).toEqual({
      window: 'week',
      kind: 'singles',
      rank: 'usd',
      minPrice: 1,
    })
    expect(parseTrendsQuery({ window: 'all_time', kind: 'x', rank: 'nope', min: '7' })).toEqual({
      window: 'week',
      kind: 'singles',
      rank: 'usd',
      minPrice: 1,
    })
  })

  it('reads a full state, first value of a repeated key', () => {
    expect(
      parseTrendsQuery({ window: ['month', 'day'], kind: 'sealed', rank: 'pct', min: '20' }),
    ).toEqual({ window: 'month', kind: 'sealed', rank: 'pct', minPrice: 20 })
  })

  it('omits defaults and keeps keys it does not own', () => {
    expect(
      trendsQuery(
        { window: 'week', kind: 'singles', rank: 'usd', minPrice: 1 },
        { card: 'abc', window: 'day' },
      ),
    ).toEqual({ card: 'abc' })
    expect(trendsQuery({ window: 'year', kind: 'sealed', rank: 'pct', minPrice: 5 })).toEqual({
      window: 'year',
      kind: 'sealed',
      rank: 'pct',
      min: '5',
    })
  })

  it('round-trips', () => {
    const state = { window: 'two_year', kind: 'sealed', rank: 'pct', minPrice: 100 } as const
    expect(parseTrendsQuery(trendsQuery(state) as Record<string, string>)).toEqual(state)
  })
})

describe('labels and shapes', () => {
  it('words the price tiers and rarities, unknown keys as themselves', () => {
    expect(priceTierLabel('under_1')).toBe('Under $1')
    expect(priceTierLabel('100_plus')).toBe('$100+')
    expect(priceTierLabel('weird')).toBe('weird')
    expect(rarityLabel('mythic')).toBe('Mythic')
    expect(bucketRows([{ key: 'rare', stats: stats() }], rarityLabel)[0]?.label).toBe('Rare')
  })

  it('splits breadth into shares summing to 100, all zero when nothing is priced', () => {
    expect(breadthShares(stats())).toEqual({ up: 60, unchanged: 10, down: 30 })
    expect(breadthShares(stats({ up: 0, down: 0, unchanged: 0, priced: 0 }))).toEqual({
      up: 0,
      unchanged: 0,
      down: 0,
    })
  })

  it('shapes a stats movement for StatChangeLine through the valueChange seam', () => {
    expect(statsChange(stats(), formatUsd, 'week', '2026-12-15')).toEqual({
      text: '+$12.50',
      pctText: '+12.5%',
      direction: 'up',
      window: 'week',
      asOf: '2026-12-15',
    })
    expect(
      statsChange(stats({ change_usd: '-3.00', change_pct: null }), formatUsd, 'day', null),
    ).toMatchObject({ text: '−$3.00', pctText: null, direction: 'down' })
  })

  it('dates the comparison, or says only the as-of date without a baseline', () => {
    expect(comparisonLine({ as_of: null, baseline: null })).toBeNull()
    expect(comparisonLine({ as_of: '2026-12-15', baseline: null })).toMatch(/^Prices as of .+\.$/)
    const line = comparisonLine({ as_of: '2026-12-15', baseline: '2026-12-08' })
    expect(line).toContain('compared with')
    expect(line).toContain('2026')
  })
})
