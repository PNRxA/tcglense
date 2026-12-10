import { describe, expect, it } from 'vitest'
import type { SharedCard } from '@/lib/api'
import {
  MAX_SHARED_SCOPE_DECKS,
  contentionLabel,
  deckRowContention,
  parseSharedScope,
  sharedScopeQuery,
  sharedTotalsLine,
} from '../sharedCards'

describe('parseSharedScope', () => {
  it('reads every deck by default', () => {
    expect(parseSharedScope({})).toEqual({ kind: 'all' })
  })

  it('reads a folder, which wins over a deck list', () => {
    expect(parseSharedScope({ folder: '4' })).toEqual({ kind: 'folder', id: 4 })
    expect(parseSharedScope({ folder: '4', decks: '1,2' })).toEqual({ kind: 'folder', id: 4 })
  })

  it('reads a deck list, dropping junk and repeats', () => {
    expect(parseSharedScope({ decks: '3,1,x,3,-2, 7 ,0' })).toEqual({
      kind: 'decks',
      ids: [3, 1, 7],
    })
    expect(parseSharedScope({ decks: ['5,6', '9'] })).toEqual({ kind: 'decks', ids: [5, 6] })
  })

  it('reads a rotted link as every deck', () => {
    expect(parseSharedScope({ decks: 'nope' })).toEqual({ kind: 'all' })
    expect(parseSharedScope({ folder: 'x' })).toEqual({ kind: 'all' })
    expect(parseSharedScope({ folder: '1.5' })).toEqual({ kind: 'all' })
  })

  it('caps a deck list at the API’s limit', () => {
    const ids = Array.from({ length: MAX_SHARED_SCOPE_DECKS + 5 }, (_, i) => i + 1)
    const scope = parseSharedScope({ decks: ids.join(',') })
    expect(scope.kind === 'decks' && scope.ids.length).toBe(MAX_SHARED_SCOPE_DECKS)
  })
})

describe('sharedScopeQuery', () => {
  it('round-trips through parseSharedScope', () => {
    for (const scope of [
      { kind: 'all' as const },
      { kind: 'folder' as const, id: 9 },
      { kind: 'decks' as const, ids: [4, 2] },
    ]) {
      const query = sharedScopeQuery(scope) as Record<string, string>
      expect(parseSharedScope(query)).toEqual(scope)
    }
    expect(sharedScopeQuery({ kind: 'all' })).toEqual({})
  })
})

const sol: SharedCard = {
  card: { id: 'sol-a', name: 'Sol Ring' } as SharedCard['card'],
  owned: 1,
  required: 4,
  short_by: 3,
  decks: [
    { id: 1, name: 'Goblins', quantity: 2, card_ids: ['sol-a', 'sol-foil'] },
    { id: 2, name: 'Elves', quantity: 1, card_ids: ['sol-b'] },
    { id: 3, name: 'Zombies', quantity: 1, card_ids: ['sol-a'] },
  ],
}
const tower: SharedCard = {
  card: { id: 'tower', name: 'Command Tower' } as SharedCard['card'],
  owned: 1,
  required: 2,
  short_by: 1,
  decks: [
    { id: 2, name: 'Elves', quantity: 1, card_ids: ['tower'] },
    { id: 3, name: 'Zombies', quantity: 1, card_ids: ['tower'] },
  ],
}

describe('deckRowContention', () => {
  it('marks every printing this deck runs of a contended card, naming the other decks', () => {
    const rows = deckRowContention([sol, tower], 1)
    expect([...rows.keys()].sort()).toEqual(['sol-a', 'sol-foil'])
    const row = rows.get('sol-foil')!
    expect(row).toMatchObject({ name: 'Sol Ring', owned: 1, required: 4, shortBy: 3, quantity: 2 })
    expect(row.others.map((d) => d.id)).toEqual([2, 3])
  })

  it('matches by this deck’s own printings, not the card’s representative', () => {
    const rows = deckRowContention([sol, tower], 2)
    expect([...rows.keys()].sort()).toEqual(['sol-b', 'tower'])
    expect(rows.has('sol-a')).toBe(false)
  })

  it('marks nothing on a deck no entry names', () => {
    expect(deckRowContention([sol, tower], 99).size).toBe(0)
    expect(deckRowContention([], 1).size).toBe(0)
  })
})

describe('contentionLabel', () => {
  it('names the other decks, the copies held and the shortfall', () => {
    const row = deckRowContention([tower], 2).get('tower')!
    expect(contentionLabel(row)).toBe(
      'Shared with Zombies (1). You own 1 copy of Command Tower and your decks run 2 — 1 short of building them all at once.',
    )
    const many = deckRowContention([{ ...sol, owned: 2, short_by: 2 }], 1).get('sol-a')!
    expect(contentionLabel(many)).toContain('Shared with Elves (1), Zombies (1).')
    expect(contentionLabel(many)).toContain('You own 2 copies of Sol Ring')
  })
})

describe('sharedTotalsLine', () => {
  it('counts cards and short copies, singular and plural', () => {
    expect(sharedTotalsLine({ cards: 1, copies_short: 1 }, 2)).toBe(
      '1 card · 1 copy short across 2 decks',
    )
    expect(sharedTotalsLine({ cards: 3, copies_short: 5 }, 4)).toBe(
      '3 cards · 5 copies short across 4 decks',
    )
  })
})
