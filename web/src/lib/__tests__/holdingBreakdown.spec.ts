import { describe, expect, it } from 'vitest'
import type { BreakdownBucket, HoldingBreakdown } from '@/lib/api'
import {
  BREAKDOWN_FACETS,
  breakdownBars,
  bucketColor,
  bucketEdge,
  bucketLabel,
  deckStatSwatch,
  hasBreakdown,
  swatchStyle,
} from '../holdingBreakdown'

function bucket(key: string, value_usd: string | null, copies = 1): BreakdownBucket {
  return { key, cards: 1, copies, value_usd }
}

describe('bucketLabel', () => {
  it('words the server keys per facet', () => {
    expect(bucketLabel('rarity', 'mythic')).toBe('Mythic')
    expect(bucketLabel('rarity', 'unknown')).toBe('Unknown rarity')
    expect(bucketLabel('color', 'multicolor')).toBe('Multicolour')
    expect(bucketLabel('color', 'colorless')).toBe('Colourless')
    expect(bucketLabel('card_type', 'creature')).toBe('Creature')
    expect(bucketLabel('card_type', 'other')).toBe('Other')
    expect(bucketLabel('finish', 'foil')).toBe('Foil')
    expect(bucketLabel('finish', 'regular')).toBe('Regular')
  })

  it('renders a key it does not know as itself, capitalised', () => {
    expect(bucketLabel('rarity', 'bonus')).toBe('Bonus')
    expect(bucketLabel('color', 'ultraviolet')).toBe('Ultraviolet')
    expect(bucketLabel('card_type', 'battle')).toBe('Battle')
    // A finish the server might add later (etched) must not read as Regular.
    expect(bucketLabel('finish', 'etched')).toBe('Etched')
  })
})

describe('bucketColor', () => {
  it('draws rarity and finish through design-system tokens, never a palette literal', () => {
    expect(bucketColor('rarity', 'rare')).toBe('var(--rarity-rare)')
    expect(bucketColor('rarity', 'common')).toBe('var(--muted-foreground)')
    expect(bucketColor('rarity', 'special')).toBe('var(--primary)')
    expect(bucketColor('finish', 'foil')).toBe('var(--foil)')
    expect(bucketColor('finish', 'regular')).toBe('var(--primary)')
    expect(bucketColor('card_type', 'creature')).toBe('var(--primary)')
  })

  it('draws colour identity in the mana tokens, never a literal hex', () => {
    expect(bucketColor('color', 'blue')).toBe('var(--mana-blue)')
    expect(bucketColor('color', 'multicolor')).toBe('var(--mana-multicolor)')
    expect(bucketColor('color', 'nope')).toBe('var(--primary)')
  })
})

describe('bucketEdge', () => {
  it('outlines only the two mana poles', () => {
    expect(bucketEdge('color', 'white')).toBe('var(--mana-white-edge)')
    expect(bucketEdge('color', 'black')).toBe('var(--mana-black-edge)')
    expect(bucketEdge('color', 'blue')).toBeNull()
    expect(bucketEdge('rarity', 'common')).toBeNull()
  })
})

describe('swatchStyle', () => {
  it('adds an inset hairline only when there is an edge', () => {
    expect(swatchStyle('var(--mana-red)', null)).toEqual({ backgroundColor: 'var(--mana-red)' })
    expect(swatchStyle('var(--mana-white)', 'var(--mana-white-edge)')).toEqual({
      backgroundColor: 'var(--mana-white)',
      boxShadow: 'inset 0 0 0 1px var(--mana-white-edge)',
    })
  })
})

describe('deckStatSwatch', () => {
  it("paints the deck composition's colour keys with the mana tokens", () => {
    expect(deckStatSwatch({ key: 'U', color: '#3b82f6' })).toEqual({
      backgroundColor: 'var(--mana-blue)',
    })
    expect(deckStatSwatch({ key: 'B', color: '#374151' })).toEqual({
      backgroundColor: 'var(--mana-black)',
      boxShadow: 'inset 0 0 0 1px var(--mana-black-edge)',
    })
  })

  it('keeps any other bucket on its own colour, or the accent', () => {
    expect(deckStatSwatch({ key: 'ramp', color: '#123456' })).toEqual({
      backgroundColor: '#123456',
    })
    // A curve bucket keyed like a colour but carrying no colour is not a colour bucket.
    expect(deckStatSwatch({ key: 'C', color: null })).toEqual({
      backgroundColor: 'var(--primary)',
    })
  })
})

describe('breakdownBars', () => {
  it('keeps the server order and shares each bar against the facet total', () => {
    const bars = breakdownBars('rarity', [
      bucket('common', '10.00', 40),
      bucket('rare', '30.00', 2),
      bucket('unknown', null, 3),
    ])
    expect(bars.map((b) => b.key)).toEqual(['common', 'rare', 'unknown'])
    expect(bars[0]!.share).toBeCloseTo(0.25)
    expect(bars[1]!.share).toBeCloseTo(0.75)
    // An unpriced bucket is still a bar (its copies are real) at zero share.
    expect(bars[2]!.share).toBe(0)
    expect(bars[2]!.valueUsd).toBeNull()
    expect(bars[2]!.copies).toBe(3)
    expect(bars[1]!.label).toBe('Rare')
    expect(bars[1]!.color).toBe('var(--rarity-rare)')
  })

  it('draws every bar at zero when nothing in the facet is priced', () => {
    const bars = breakdownBars('finish', [bucket('regular', null), bucket('foil', null)])
    expect(bars.map((b) => b.share)).toEqual([0, 0])
  })
})

describe('hasBreakdown', () => {
  const empty: HoldingBreakdown = {
    summary: { unique_cards: 0, total_cards: 0, total_value_usd: null, bulk_value_usd: null },
    rarity: [],
    color: [],
    card_type: [],
    finish: [],
    top: [],
    unpriced_cards: 0,
  }

  it('is false for nothing and for an empty breakdown', () => {
    expect(hasBreakdown(undefined)).toBe(false)
    expect(hasBreakdown(empty)).toBe(false)
  })

  it('is true once any facet has a bucket', () => {
    expect(hasBreakdown({ ...empty, finish: [bucket('regular', null)] })).toBe(true)
  })

  it('offers the four facets in a fixed order', () => {
    expect(BREAKDOWN_FACETS.map((f) => f.key)).toEqual(['rarity', 'color', 'card_type', 'finish'])
  })
})
