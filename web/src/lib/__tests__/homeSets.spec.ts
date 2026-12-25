import { describe, expect, it } from 'vitest'
import type { CardSet } from '@/lib/api'
import { newestSets } from '../homeSets'

const set = (code: string, released_at: string | null, over: Partial<CardSet> = {}) =>
  ({ code, released_at, card_count: 100, parent_set_code: null, ...over }) as CardSet
const today = new Date(2026, 5, 15)
const codes = (sets: CardSet[], limit = 6) => newestSets(sets, today, limit).map((s) => s.code)

describe('newestSets', () => {
  it('lists sets already out, newest first, up to the limit', () => {
    const sets = [
      set('old', '2020-01-01'),
      set('today', '2026-06-15'),
      set('tomorrow', '2026-06-16'),
      set('recent', '2026-05-01'),
    ]
    expect(codes(sets)).toEqual(['today', 'recent', 'old'])
    expect(codes(sets, 2)).toEqual(['today', 'recent'])
  })

  it('leaves out sub-sets, empty sets and sets without a date', () => {
    expect(
      codes([
        set('main', '2026-01-01'),
        set('tokens', '2026-01-01', { parent_set_code: 'main' }),
        set('empty', '2026-02-01', { card_count: 0 }),
        set('undated', null),
      ]),
    ).toEqual(['main'])
  })
})
