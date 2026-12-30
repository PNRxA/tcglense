import { describe, expect, it } from 'vitest'
import type { CollectionSet } from '@/lib/api'
import { leadingSets } from '@/lib/holdingOverview'
import {
  isSetComplete,
  listSetProgress,
  parseSetProgressSort,
  setPercentLabel,
  setProgressSummary,
  type SetProgressSort,
} from '@/lib/setProgress'

const set = (
  code: string,
  owned: number,
  size: number,
  value: string | null = null,
  over: Partial<CollectionSet> = {},
) =>
  ({
    code,
    name: code.toUpperCase(),
    released_at: null,
    owned_cards: owned,
    card_count: size,
    owned_value_usd: value,
    ...over,
  }) as CollectionSet

describe('setPercentLabel', () => {
  it.each([
    [299, 300, '99%'],
    [1999, 2000, '99%'],
    [1, 300, '<1%'],
    [3, 300, '1%'],
    [58, 100, '58%'],
    [29, 50, '58%'],
    [300, 300, '100%'],
    [7, 5, '100%'],
    [3, 0, null],
  ])('reads %i of %i as %s', (owned, size, label) => {
    expect(setPercentLabel({ owned_cards: owned, card_count: size })).toBe(label)
  })
})

describe('isSetComplete', () => {
  it('needs every card, of a set whose size is known', () => {
    expect(isSetComplete({ owned_cards: 5, card_count: 5 })).toBe(true)
    expect(isSetComplete({ owned_cards: 7, card_count: 5 })).toBe(true)
    expect(isSetComplete({ owned_cards: 4, card_count: 5 })).toBe(false)
    expect(isSetComplete({ owned_cards: 4, card_count: 0 })).toBe(false)
  })
})

describe('listSetProgress', () => {
  const sets = [
    set('done', 10, 10, '5.00', { name: 'Beta', released_at: '2020-01-01' }),
    set('near', 9, 10, null, { name: 'Alpha', released_at: '2024-06-01' }),
    set('big', 40, 400, '90.00', { name: 'Gamma', released_at: '2022-01-01' }),
    set('zero', 9, 90, '0.00', { name: 'Delta' }),
    set('odd', 2, 0, '1.00', { name: 'Epsilon', released_at: '1999-01-01' }),
  ]
  const codes = (sort: SetProgressSort, query?: string) =>
    listSetProgress(sets, sort, query).map((row) => row.code)

  it('defaults to the strip’s own order', () => {
    expect(codes('cards')).toEqual(['big', 'done', 'near', 'zero', 'odd'])
    expect(codes('cards')).toEqual(
      leadingSets(sets, 'owned', () => null, sets.length).map((row) => row.code),
    )
  })

  it('puts what to finish next first, then the finished sets, then those of unknown size', () => {
    // big and zero are both a tenth done: the one with more cards leads.
    expect(codes('closest')).toEqual(['near', 'big', 'zero', 'done', 'odd'])
  })

  it('orders by value, release and name, with the unknowns last', () => {
    expect(codes('value')).toEqual(['big', 'done', 'odd', 'zero', 'near'])
    expect(codes('newest')).toEqual(['near', 'big', 'done', 'odd', 'zero'])
    expect(codes('name')).toEqual(['near', 'done', 'zero', 'odd', 'big'])
  })

  it('keeps the given order on a full tie, and never reorders its input', () => {
    const tied = [set('b', 1, 10), set('a', 1, 10)]
    expect(listSetProgress(tied, 'cards').map((row) => row.code)).toEqual(['b', 'a'])
    expect(listSetProgress(tied, 'name').map((row) => row.code)).toEqual(['a', 'b'])
    expect(tied.map((row) => row.code)).toEqual(['b', 'a'])
  })

  it('narrows by name or code, ignoring case and stray spaces', () => {
    expect(codes('cards', '  ALPHA ')).toEqual(['near'])
    expect(codes('cards', 'don')).toEqual(['done'])
    expect(codes('cards', 'nothing')).toEqual([])
  })
})

describe('parseSetProgressSort', () => {
  it('falls back to the default for anything it does not know', () => {
    expect(parseSetProgressSort('closest')).toBe('closest')
    for (const raw of [undefined, null, '', 'price', ['name'], 'toString']) {
      expect(parseSetProgressSort(raw)).toBe('cards')
    }
  })
})

describe('setProgressSummary', () => {
  it('counts what is started, and what is complete once something is', () => {
    expect(setProgressSummary([set('a', 1, 10)])).toBe('1 set started')
    expect(setProgressSummary([set('a', 1, 10), set('b', 10, 10)])).toBe(
      '2 sets started, 1 complete',
    )
  })
})
