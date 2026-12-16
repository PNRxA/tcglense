import { describe, expect, it } from 'vitest'
import type { PreconCatalogStats, PreconValueStats, PreconYearStats } from '@/lib/api'
import {
  CHART_COLORS,
  OTHER_COLOR,
  OTHER_KEY,
  coverageBuckets,
  coverageLine,
  identityGroups,
  identityHighlights,
  identityName,
  moreDecks,
  ratioText,
  sharePct,
  summaryFacts,
  typeSeries,
  yearRows,
} from '../preconStats'

const types = (...pairs: [string, number][]) => pairs.map(([type, count]) => ({ type, count }))

function value(overrides: Partial<PreconValueStats> = {}): PreconValueStats {
  return {
    compared: 2,
    above_msrp: 1,
    below_msrp: 1,
    at_msrp: 0,
    no_product: 3,
    shared_product: 0,
    no_msrp: 0,
    unpriced: 0,
    median_ratio: 0.7378,
    top_above: [],
    top_below: [],
    ...overrides,
  }
}

const year = (y: number | null, count: number, byType = types()): PreconYearStats => ({
  year: y,
  deck_count: count,
  by_type: byType,
  priced: count,
  median_value_usd: '10.00',
})

/** All 32 identities in the API's order (colour count, then WUBRG), every count zero. */
function allIdentities(): { color_identity: string[]; count: number }[] {
  const wubrg = ['W', 'U', 'B', 'R', 'G']
  const subsets: string[][] = []
  for (let mask = 0; mask < 32; mask++) subsets.push(wubrg.filter((_, i) => mask & (1 << i)))
  subsets.sort((a, b) => a.length - b.length)
  return subsets.map((color_identity) => ({ color_identity, count: 0 }))
}

describe('typeSeries', () => {
  it('names every type on the chart tokens in order when they fit the palette', () => {
    const series = typeSeries(types(['A', 5], ['B', 3], ['C', 1]))
    expect(series.map((s) => [s.key, s.color])).toEqual([
      ['A', CHART_COLORS[0]],
      ['B', CHART_COLORS[1]],
      ['C', CHART_COLORS[2]],
    ])
  })

  it('keeps five types as five series (the whole palette)', () => {
    const series = typeSeries(types(['A', 5], ['B', 4], ['C', 3], ['D', 2], ['E', 1]))
    expect(series).toHaveLength(5)
    expect(series.some((s) => s.key === OTHER_KEY)).toBe(false)
  })

  it('folds the smallest types into a neutral Other past the palette', () => {
    const series = typeSeries(
      types(['A', 9], ['B', 8], ['C', 7], ['D', 6], ['E', 2], ['F', 1], ['G', 1]),
    )
    expect(series.map((s) => s.key)).toEqual(['A', 'B', 'C', 'D', OTHER_KEY])
    const other = series[4]!
    expect(other.count).toBe(4)
    expect(other.color).toBe(OTHER_COLOR)
    expect(other.label).toBe('Other (3 types)')
  })
})

describe('yearRows', () => {
  it('splits each year by the drawn series, folding unnamed types into Other', () => {
    const byType = types(['A', 9], ['B', 8], ['C', 7], ['D', 6], ['E', 2], ['F', 1])
    const series = typeSeries(byType)
    const rows = yearRows(
      [year(2020, 4, types(['A', 2], ['E', 1], ['F', 1])), year(2021, 8, types(['B', 8]))],
      series,
    )
    expect(rows[0]!.segments.map((s) => [s.key, s.count])).toEqual([
      ['A', 2],
      [OTHER_KEY, 2],
    ])
    expect(rows[0]!.widthPct).toBe(50)
    expect(rows[1]!.widthPct).toBe(100)
  })

  it('keeps the undated row, labelled rather than dropped', () => {
    const rows = yearRows([year(2024, 1), year(null, 2)], [])
    expect(rows.map((r) => r.label)).toEqual(['2024', 'Undated'])
    expect(rows[1]!.key).toBe('undated')
  })
})

describe('summaryFacts', () => {
  const stats = (byYear: PreconYearStats[]) =>
    ({
      deck_count: 7,
      by_year: byYear,
      by_type: types(['A', 7]),
      value: value(),
    }) as PreconCatalogStats

  it('spans the dated years and counts the undated apart', () => {
    const facts = summaryFacts(stats([year(2019, 1), year(2024, 4), year(null, 2)]))
    expect(facts).toEqual({
      decks: 7,
      years: '2019–2024',
      yearCount: 2,
      undated: 2,
      types: 1,
      compared: 2,
    })
  })

  it('reads one year as itself and no dated year as null', () => {
    expect(summaryFacts(stats([year(2024, 7)])).years).toBe('2024')
    expect(summaryFacts(stats([year(null, 7)])).years).toBeNull()
  })
})

describe('colour identities', () => {
  it('names identities by their community names', () => {
    expect(identityName([])).toBe('Colourless')
    expect(identityName(['G'])).toBe('Green')
    expect(identityName(['W', 'U'])).toBe('Azorius')
    expect(identityName(['W', 'G'])).toBe('Selesnya')
    expect(identityName(['W', 'U', 'B'])).toBe('Esper')
    expect(identityName(['U', 'R', 'G'])).toBe('Temur')
    expect(identityName(['W', 'U', 'B', 'R'])).toBe('No green')
    expect(identityName(['W', 'U', 'B', 'R', 'G'])).toBe('Five-colour')
  })

  it('gives every one of the 32 identities a name', () => {
    for (const row of allIdentities()) {
      expect(identityName(row.color_identity)).not.toMatch(/^[WUBRG]+$/)
    }
  })

  it('groups all 32 by colour count, keeping the empty ones', () => {
    const rows = allIdentities()
    rows.find((r) => r.color_identity.join('') === 'WUB')!.count = 4
    rows.find((r) => r.color_identity.join('') === 'G')!.count = 2
    const groups = identityGroups(rows)
    expect(groups.map((g) => g.tiles.length)).toEqual([1, 5, 10, 10, 5, 1])
    expect(groups[0]!.tiles[0]).toMatchObject({ manaText: '{C}', count: 0, barPct: 0 })
    const esper = groups[3]!.tiles.find((t) => t.name === 'Esper')!
    expect(esper).toMatchObject({ manaText: '{W}{U}{B}', count: 4, barPct: 100 })
    expect(groups[1]!.total).toBe(2)

    expect(identityHighlights(rows)).toEqual({
      top: ['Esper'],
      topCount: 4,
      empty: 30,
      identities: 32,
    })
  })

  it('names no top identity when no deck has one', () => {
    expect(identityHighlights(allIdentities()).top).toEqual([])
  })
})

describe('value wording', () => {
  it('says the reach and keeps every unknown bucket, zeros included', () => {
    expect(coverageLine(value(), 5)).toBe('2 of 5 decks can be compared')
    expect(coverageBuckets(value()).map((b) => [b.key, b.count])).toEqual([
      ['no_product', 3],
      ['shared_product', 0],
      ['no_msrp', 0],
      ['unpriced', 0],
    ])
  })

  it('formats shares and ratios', () => {
    expect(sharePct(0.6)).toBe('60%')
    expect(sharePct(0.4167)).toBe('42%')
    expect(ratioText(1.2881)).toBe('1.29×')
  })

  it('counts the decks a valuable card ships in beyond those it names', () => {
    expect(moreDecks({ precon_count: 5, precons: [1, 2, 3] })).toBe(2)
    expect(moreDecks({ precon_count: 2, precons: [1, 2] })).toBe(0)
  })
})
