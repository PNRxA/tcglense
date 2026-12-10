import { describe, expect, it, vi } from 'vitest'
import { isRef, ref } from 'vue'
import { QueryClient } from '@tanstack/vue-query'
import type { SharedCard, SharedCards } from '@/lib/api'

// The shared-cards family (issue #762): what the deck page's markers ask for, and the deck
// writes that must refresh it. `useAuthedQuery` is stood in so the options it is handed can
// be read back.
const captured = vi.hoisted(() => ({
  options: null as null | {
    queryKey: unknown[]
    staleTime?: number
    queryFn: (token: string) => Promise<unknown>
  },
  data: null as SharedCards | null,
  getSharedCards: vi.fn<(...args: unknown[]) => Promise<unknown>>(async () => ({})),
}))

vi.mock('@/lib/queries', async () => {
  const { ref: vueRef } = await import('vue')
  return {
    useAuthedQuery: (options: typeof captured.options) => {
      captured.options = options
      return { data: vueRef(captured.data) }
    },
    useAuthedMutation: vi.fn<() => void>(),
  }
})

vi.mock('@/lib/api', async () => {
  const actual = await vi.importActual<typeof import('@/lib/api')>('@/lib/api')
  return { ...actual, getSharedCards: captured.getSharedCards }
})

import { useDeckContention, useSharedCardsQuery } from '@/composables/useSharedCards'
import { invalidateDeck } from '@/composables/useDecks'

function entry(over: Partial<SharedCard> = {}): SharedCard {
  return {
    card: { id: 'sol-a', name: 'Sol Ring' } as SharedCard['card'],
    owned: 1,
    required: 3,
    short_by: 2,
    decks: [
      { id: 1, name: 'Goblins', quantity: 1, card_ids: ['sol-a', 'sol-b'] },
      { id: 2, name: 'Elves', quantity: 2, card_ids: ['sol-c'] },
    ],
    ...over,
  }
}

describe('useSharedCardsQuery', () => {
  it('keys on the game and the scope as refs, and passes the scope to the read', async () => {
    const game = ref('mtg')
    const scope = ref({ kind: 'folder' as const, id: 4 })
    useSharedCardsQuery(game, scope)
    const key = captured.options!.queryKey
    expect(key[0]).toBe('deck-shared')
    expect(isRef(key[1]) && isRef(key[2])).toBe(true)
    expect(captured.options!.staleTime).toBe(0)
    await captured.options!.queryFn('tok')
    expect(captured.getSharedCards).toHaveBeenCalledWith('tok', 'mtg', { kind: 'folder', id: 4 })
  })
})

describe('useDeckContention', () => {
  it('reads every deck once, cached, and marks this deck’s contended rows', () => {
    captured.data = {
      data: [entry()],
      totals: { cards: 1, copies_short: 2 },
      deck_count: 2,
      folder: null,
    }
    const { contentionFor } = useDeckContention(ref('mtg'), ref(1))
    const key = captured.options!.queryKey as unknown[]
    expect((key[2] as { value: unknown }).value).toEqual({ kind: 'all' })
    expect(captured.options!.staleTime).toBeGreaterThan(0)
    expect(contentionFor('sol-a')?.others.map((d) => d.name)).toEqual(['Elves'])
    expect(contentionFor('sol-b')?.shortBy).toBe(2)
    // Another deck's printing of the same card is not this deck's row.
    expect(contentionFor('sol-c')).toBeNull()
    expect(contentionFor('bolt')).toBeNull()
  })

  it('never marks a maybeboard row — the read leaves maybeboards out', () => {
    captured.data = {
      data: [entry()],
      totals: { cards: 1, copies_short: 2 },
      deck_count: 2,
      folder: null,
    }
    const { contentionFor } = useDeckContention(ref('mtg'), ref(1))
    // The same printing in the main deck is contended; parked in a maybeboard it is not.
    expect(contentionFor('sol-a', false)?.shortBy).toBe(2)
    expect(contentionFor('sol-a', true)).toBeNull()
  })
})

describe('invalidateDeck', () => {
  it('refreshes the shared-cards family with every other deck read (issue #762)', () => {
    const qc = new QueryClient()
    const invalidate = vi.spyOn(qc, 'invalidateQueries')
    invalidateDeck(qc, 'mtg', 3)
    const keys = invalidate.mock.calls.flatMap(([filters]) =>
      typeof filters === 'object' && filters !== null ? [filters.queryKey] : [],
    )
    expect(keys).toContainEqual(['deck-shared', 'mtg'])
    expect(keys).toContainEqual(['deck-needed', 'mtg'])
  })
})
