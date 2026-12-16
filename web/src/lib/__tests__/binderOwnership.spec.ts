import { describe, expect, it } from 'vitest'
import type { BinderSlot, OwnedCountsMap } from '@/lib/api'
import {
  binderCards,
  binderOwnership,
  ownershipChipText,
  ownershipTooltip,
  printingOwnership,
} from '@/lib/binderOwnership'
import { makeCard } from '@/test/fixtures'

function slot(position: number, cardId: string | null, foil = false): BinderSlot {
  return {
    position,
    foil,
    card: cardId ? makeCard(cardId) : null,
    price_usd: null,
    missing_from_collection: null,
  }
}

// The visitor's own collection against someone else's binder: exact printing, both finishes.
describe('binderOwnership', () => {
  it('looks each printing up once and skips orphaned slots', () => {
    const cards = binderCards([slot(0, 'a'), slot(1, null), slot(2, 'b'), slot(3, 'a', true)])
    expect(cards.map((c) => c.id)).toEqual(['a', 'b'])
  })

  it('splits a printing by finish, zero when not held', () => {
    const counts: OwnedCountsMap = { a: { quantity: 1, foil_quantity: 2 } }
    expect(printingOwnership(counts, 'a')).toEqual({ owned: 3, nonFoil: 1, foil: 2 })
    expect(printingOwnership(counts, 'z')).toEqual({ owned: 0, nonFoil: 0, foil: 0 })
  })

  it('answers each slot with its printing and whether its finish is held', () => {
    const counts: OwnedCountsMap = { a: { quantity: 1, foil_quantity: 0 } }
    const { bySlot } = binderOwnership(
      [slot(0, 'a'), slot(1, 'a', true), slot(2, 'b')],
      counts,
      3,
      3,
    )
    expect(bySlot.get(0)).toMatchObject({ owned: 1, inFinish: true, slotFoil: false })
    expect(bySlot.get(1)).toMatchObject({ owned: 1, inFinish: false, slotFoil: true })
    expect(bySlot.get(2)).toMatchObject({ owned: 0, inFinish: false })
  })

  it('caps the match per printing at the copies owned', () => {
    // Three slots of one printing and one copy owned: 1, not 3. Two of another, five owned: 2.
    const counts: OwnedCountsMap = {
      a: { quantity: 1, foil_quantity: 0 },
      b: { quantity: 0, foil_quantity: 5 },
    }
    const slots = [slot(0, 'a'), slot(1, 'a'), slot(2, 'a', true), slot(3, 'b'), slot(4, 'b')]
    const { summary } = binderOwnership([...slots, slot(5, 'c'), slot(6, null)], counts, 3, 3)
    expect(summary.matched).toBe(3)
    // The orphaned slot isn't a card the visitor could hold.
    expect(summary.total).toBe(6)
  })

  it('lists the pages holding an owned printing, ascending and once each', () => {
    const counts: OwnedCountsMap = { a: { quantity: 1, foil_quantity: 0 } }
    // 2×2 pages: positions 0–3 page 0, 4–7 page 1, 8–11 page 2, 12+ page 3.
    const slots = [slot(13, 'a'), slot(1, 'a'), slot(2, 'a'), slot(5, 'b'), slot(9, 'a')]
    expect(binderOwnership(slots, counts, 2, 2).summary.pages).toEqual([0, 2, 3])
    expect(binderOwnership(slots, {}, 2, 2).summary).toEqual({ matched: 0, total: 5, pages: [] })
  })

  it('words the chip and its tooltip', () => {
    const counts: OwnedCountsMap = { a: { quantity: 1, foil_quantity: 0 } }
    const { bySlot } = binderOwnership([slot(0, 'a'), slot(1, 'a', true)], counts, 3, 3)
    expect(ownershipChipText(bySlot.get(0)!)).toBe('You own 1')
    expect(ownershipChipText(bySlot.get(1)!)).toBe('You own 1 · non-foil')
    expect(ownershipTooltip(bySlot.get(0)!)).toBe(
      'Your collection holds 1 copy of this printing — 1 non-foil, 0 foil',
    )
    const foilOnly = binderOwnership(
      [slot(0, 'a')],
      { a: { quantity: 0, foil_quantity: 2 } },
      3,
      3,
    ).bySlot.get(0)!
    expect(ownershipChipText(foilOnly)).toBe('You own 2 · foil')
    expect(ownershipTooltip(foilOnly)).toBe(
      'Your collection holds 2 copies of this printing — 0 non-foil, 2 foil',
    )
  })
})
