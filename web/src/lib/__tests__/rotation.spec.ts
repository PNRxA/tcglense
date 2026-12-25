import { describe, expect, it } from 'vitest'
import type { CollectionRotation } from '@/lib/api'
import {
  collectionRotationFigures,
  collectionRotationHeadline,
  formatRotationDate,
  leavingStandardLocation,
  rotationChipLabel,
  rotationHeadline,
  rotationSetNames,
} from '../rotation'

const collection: CollectionRotation = {
  rotates_on: '2030-02-03',
  sets: [],
  unique_cards: 12,
  copies: 31,
  value_usd: '45.20',
  unpriced_cards: 0,
}

describe('rotation wording', () => {
  it('reads the date as a local day, so no time zone moves it', () => {
    const before = process.env.TZ
    try {
      for (const zone of ['Pacific/Honolulu', 'UTC', 'Pacific/Kiritimati']) {
        process.env.TZ = zone
        expect(formatRotationDate('2030-02-03')).toBe('February 3, 2030')
      }
    } finally {
      if (before === undefined) delete process.env.TZ
      else process.env.TZ = before
    }
    expect(formatRotationDate('2030-02-03', 'short')).toBe('Feb 3, 2030')
    expect(formatRotationDate('soon')).toBe('soon')
  })

  it('agrees in number, and names copies only when they differ from the cards', () => {
    const rotates_on = '2030-02-03'
    expect(rotationHeadline({ rotates_on, cards: 12, copies: 31 })).toBe(
      '12 cards (31 copies) leave Standard on February 3, 2030',
    )
    expect(rotationHeadline({ rotates_on, cards: 1, copies: 4 })).toBe(
      '1 card (4 copies) leaves Standard on February 3, 2030',
    )
    expect(rotationHeadline({ rotates_on, cards: 1, copies: 1 })).toBe(
      '1 card leaves Standard on February 3, 2030',
    )
    expect(rotationChipLabel({ rotates_on, cards: 2 })).toBe(
      '2 cards leave Standard on Feb 3, 2030',
    )
  })

  it('lists the sets as a sentence', () => {
    const sets = ['A', 'B', 'C'].map((name) => ({ name }))
    expect(rotationSetNames(sets.slice(0, 1))).toBe('A')
    expect(rotationSetNames(sets)).toBe('A, B, and C')
  })

  it('words the collection figures without calling an unknown price zero', () => {
    expect(collectionRotationHeadline(collection)).toBe(
      '12 cards you own leave Standard on February 3, 2030',
    )
    expect(collectionRotationHeadline({ ...collection, unique_cards: 1 })).toBe(
      '1 card you own leaves Standard on February 3, 2030',
    )
    expect(collectionRotationFigures(collection, '$45.20')).toBe('31 copies worth $45.20')
    expect(collectionRotationFigures({ ...collection, unpriced_cards: 2 }, '$45.20')).toBe(
      '31 copies worth $45.20 · 2 cards have no price',
    )
    expect(collectionRotationFigures({ ...collection, copies: 1 }, null)).toBe(
      '1 copy · no prices yet',
    )
  })

  it('links to the filtered collection browse', () => {
    expect(leavingStandardLocation('mtg')).toEqual({
      path: '/collection/mtg/cards',
      query: { leaving: 'standard' },
    })
  })
})
