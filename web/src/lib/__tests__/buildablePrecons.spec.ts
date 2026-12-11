import { describe, expect, it } from 'vitest'
import {
  BUILDABLE_SORTS,
  buildableCostLine,
  buildableProgressLine,
  formatShare,
  isBuildableSort,
  isComplete,
  preconNeedTitle,
  preconPriceTitle,
  preconWantLine,
  sharePercent,
} from '@/lib/buildablePrecons'
import type { BuildablePrecon } from '@/lib/api'

type Row = Omit<BuildablePrecon, 'precon'>

function row(over: Partial<Row> = {}): Row {
  return {
    total: 100,
    owned: 70,
    missing_count: 30,
    missing_cards: 25,
    nonbasic_total: 70,
    nonbasic_owned: 58,
    nonbasic_missing_count: 12,
    share: 0.8286,
    missing_cheapest_usd: '41.20',
    missing_unpriced_cards: 0,
    ...over,
  }
}

const usd = (raw: string | null | undefined) => (raw == null ? null : `$${raw}`)

describe('the ranking sorts', () => {
  it('are the API’s two, closest to complete first', () => {
    expect(BUILDABLE_SORTS.map((s) => s.value)).toEqual(['share', 'cost'])
    expect(isBuildableSort('share')).toBe(true)
    expect(isBuildableSort('cost')).toBe(true)
    // The public browse's own sorts are not rankings.
    expect(isBuildableSort('price')).toBe(false)
    expect(isBuildableSort(undefined)).toBe(false)
  })
})

describe('formatShare', () => {
  it('floors, so a deck one card short never reads 100% and a sliver never reads 0%', () => {
    expect(formatShare(0.8286)).toBe('82%')
    expect(formatShare(0.999)).toBe('99%')
    expect(formatShare(1)).toBe('100%')
    expect(formatShare(0.004)).toBe('<1%')
    expect(formatShare(0)).toBe('0%')
  })

  it('keeps an exact share whole despite floating point (0.58 * 100 is 57.99…)', () => {
    expect(formatShare(0.29)).toBe('29%')
    expect(formatShare(0.57)).toBe('57%')
    expect(formatShare(0.58)).toBe('58%')
    expect(formatShare(0.9999)).toBe('99%')
    expect(sharePercent(0.58)).toBe(58)
    expect(sharePercent(0.2899)).toBe(28)
    expect(sharePercent(1.2)).toBe(100)
    expect(sharePercent(-0.1)).toBe(0)
  })
})

describe('buildableProgressLine', () => {
  it('counts the non-basic cards to go, naming missing basic lands on their own', () => {
    expect(buildableProgressLine(row())).toBe('82% · 12 cards + 18 basic lands to go')
    expect(buildableProgressLine(row({ missing_count: 12 }))).toBe('82% · 12 cards to go')
    expect(buildableProgressLine(row({ missing_count: 2, nonbasic_missing_count: 1 }))).toBe(
      '82% · 1 card + 1 basic land to go',
    )
  })

  it('says only basic lands are left when that is all that is', () => {
    expect(
      buildableProgressLine(row({ share: 1, missing_count: 5, nonbasic_missing_count: 0 })),
    ).toBe('100% · just 5 basic lands to go')
  })

  it('calls a deck with nothing missing complete', () => {
    expect(
      buildableProgressLine(row({ share: 1, missing_count: 0, nonbasic_missing_count: 0 })),
    ).toBe('Complete')
    expect(isComplete(row({ missing_count: 0 }))).toBe(true)
    expect(isComplete(row())).toBe(false)
  })
})

describe('buildableCostLine', () => {
  it('states a fully priced cost plainly', () => {
    expect(buildableCostLine(row(), usd)).toEqual({
      text: '$41.20 to finish',
      title: 'The missing cards at their cheapest printings.',
    })
  })

  it('marks a cost with an unpriced card behind it as a floor', () => {
    const line = buildableCostLine(row({ missing_unpriced_cards: 2 }), usd)
    expect(line?.text).toBe('at least $41.20 to finish')
    expect(line?.title).toContain('2 cards have no price')
    expect(buildableCostLine(row({ missing_unpriced_cards: 1 }), usd)?.title).toContain(
      '1 card has no price',
    )
  })

  it('says the missing cards are unpriced rather than $0 when none of them is priced', () => {
    const line = buildableCostLine(
      row({ missing_cheapest_usd: null, missing_unpriced_cards: 3 }),
      usd,
    )
    expect(line?.text).toBe('no prices for the missing cards')
    expect(line?.text).not.toContain('$')
    expect(line?.title).not.toContain('$')
  })

  it('says nothing for a complete deck', () => {
    expect(buildableCostLine(row({ missing_count: 0, missing_cheapest_usd: null }), usd)).toBeNull()
  })
})

describe('a precon’s missing-card wording', () => {
  const entry = { needed: 1, required: 2, owned: 1 }

  it('reads the precon’s copies against the collection’s, any printing', () => {
    expect(preconWantLine(entry)).toBe('deck runs 2 · own 1')
    expect(preconNeedTitle(entry)).toBe(
      'You need 1 more: the deck runs 2 and your collection holds 1 in any printing',
    )
    expect(preconPriceTitle(entry)).toContain('The 1 missing copy at the printing the deck ships')
    expect(preconPriceTitle({ needed: 3 })).toContain('The 3 missing copies')
  })
})
