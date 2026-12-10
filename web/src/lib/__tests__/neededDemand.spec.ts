import { describe, expect, it } from 'vitest'
import type { NeededCard } from '@/lib/api'
import {
  DEFAULT_NEED_DEMAND,
  NEED_DEMAND_OPTIONS,
  isNeedDemand,
  neededTitle,
  neededWantLine,
} from '../neededDemand'

function entry(over: Partial<NeededCard>): NeededCard {
  return {
    card: { id: 'x', name: 'Sol Ring' } as NeededCard['card'],
    needed: 1,
    required: 2,
    owned: 1,
    decks: [],
    held_usd: null,
    cheapest_usd: null,
    ...over,
  }
}

describe('need demand options', () => {
  it('offers sum (the default) and max, and validates stored values', () => {
    expect(NEED_DEMAND_OPTIONS.map((o) => o.value)).toEqual(['sum', 'max'])
    expect(DEFAULT_NEED_DEMAND).toBe('sum')
    expect(isNeedDemand('max')).toBe(true)
    expect(isNeedDemand('sum')).toBe(true)
    expect(isNeedDemand('min')).toBe(false)
    expect(isNeedDemand(null)).toBe(false)
  })
})

describe('neededWantLine', () => {
  it('words required for the scope and the demand mode', () => {
    const e = entry({ required: 3, owned: 1 })
    expect(neededWantLine(e, false, 'sum')).toBe('want 3 · own 1')
    expect(neededWantLine(e, false, 'max')).toBe('biggest deck wants 3 · own 1')
    expect(neededWantLine(e, true, 'sum')).toBe('this deck wants 3 · own 1')
    expect(neededWantLine(e, true, 'max')).toBe('this deck wants 3 · own 1')
  })
})

describe('neededTitle', () => {
  it('explains a game-wide shortfall under each demand mode', () => {
    expect(neededTitle(entry({ needed: 3, required: 4, owned: 1 }), false, 'sum')).toBe(
      'You need 3 more (your decks want 4, you own 1)',
    )
    expect(neededTitle(entry({ needed: 1, required: 2, owned: 1 }), false, 'max')).toBe(
      'You need 1 more for the deck that wants the most (it wants 2, you own 1)',
    )
  })

  it('says when another deck holds the copies, only under sum', () => {
    // Scoped under sum: wants 1, owns 1, still needs 1 — the copy is spoken for.
    const spokenFor = entry({ needed: 1, required: 1, owned: 1 })
    expect(neededTitle(spokenFor, true, 'sum')).toContain('your other decks want those copies')
    const plain = entry({ needed: 1, required: 2, owned: 1 })
    expect(neededTitle(plain, true, 'sum')).toBe(
      'You need 1 more for this deck (it wants 2, you own 1)',
    )
    expect(neededTitle(plain, true, 'max')).toBe(
      'You need 1 more for this deck (it wants 2, you own 1)',
    )
  })
})
