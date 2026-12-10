import { beforeEach, describe, expect, it, vi } from 'vitest'
import { defineComponent, h, ref } from 'vue'
import { flushPromises, mount } from '@vue/test-utils'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'

// The snapshot hooks (issue #764): the list and the diff are read only when enabled, and each
// write refreshes exactly what it moves — a take only the list; a restore the deck (detail,
// list header, analysis, every snapshot diff — through `invalidateDeck`) and the list; a
// delete the list, dropping its own diff from the cache.

const mocks = vi.hoisted(() => ({
  getDeckSnapshots: vi.fn<(...args: unknown[]) => Promise<unknown>>(),
  getDeckSnapshotDiff: vi.fn<(...args: unknown[]) => Promise<unknown>>(),
  createDeckSnapshot: vi.fn<(...args: unknown[]) => Promise<unknown>>(),
  restoreDeckSnapshot: vi.fn<(...args: unknown[]) => Promise<unknown>>(),
  deleteDeckSnapshot: vi.fn<(...args: unknown[]) => Promise<unknown>>(),
}))

vi.mock('@/stores/auth', () => ({
  useAuthStore: () => ({
    isAuthenticated: true,
    authFetch: <T>(fn: (token: string) => Promise<T>) => fn('tok'),
  }),
}))

vi.mock('@/lib/api/decks', async () => {
  const actual = await vi.importActual<typeof import('@/lib/api/decks')>('@/lib/api/decks')
  return { ...actual, ...mocks }
})

import {
  useCreateDeckSnapshotMutation,
  useDeckSnapshotDiffQuery,
  useDeckSnapshotsQuery,
  useDeleteDeckSnapshotMutation,
  useRestoreDeckSnapshotMutation,
} from '@/composables/useDeckSnapshots'

function withSetup<T>(fn: () => T) {
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  const invalidate = vi.spyOn(qc, 'invalidateQueries')
  const remove = vi.spyOn(qc, 'removeQueries')
  let result!: T
  mount(
    defineComponent({
      setup() {
        result = fn()
        return () => h('div')
      },
    }),
    { global: { plugins: [[VueQueryPlugin, { queryClient: qc }]] } },
  )
  const keys = () =>
    invalidate.mock.calls.map(
      ([filters]) => (filters as { queryKey?: readonly unknown[] } | undefined)?.queryKey,
    )
  return { result, keys, remove }
}

beforeEach(() => {
  for (const mock of Object.values(mocks)) mock.mockReset().mockResolvedValue({ data: [] })
})

describe('snapshot reads', () => {
  it('reads the list only once enabled, keyed by game and deck', async () => {
    const open = ref(false)
    withSetup(() => useDeckSnapshotsQuery(ref('mtg'), ref(7), open))
    await flushPromises()
    expect(mocks.getDeckSnapshots).not.toHaveBeenCalled()
    open.value = true
    await flushPromises()
    expect(mocks.getDeckSnapshots).toHaveBeenCalledWith('tok', 'mtg', 7)
  })

  it('reads one diff per snapshot id', async () => {
    const id = ref(3)
    withSetup(() => useDeckSnapshotDiffQuery(ref('mtg'), ref(7), id))
    await flushPromises()
    expect(mocks.getDeckSnapshotDiff).toHaveBeenLastCalledWith('tok', 'mtg', 7, 3)
    id.value = 4
    await flushPromises()
    expect(mocks.getDeckSnapshotDiff).toHaveBeenLastCalledWith('tok', 'mtg', 7, 4)
  })
})

describe('snapshot writes', () => {
  it('a take refreshes the list only', async () => {
    const { result, keys } = withSetup(() => useCreateDeckSnapshotMutation())
    await result.mutateAsync({ game: 'mtg', deckId: 7, label: 'v1' })
    expect(mocks.createDeckSnapshot).toHaveBeenCalledWith('tok', 'mtg', 7, 'v1')
    expect(keys()).toEqual([['deck-snapshots', 'mtg', 7]])
  })

  it('a restore refreshes the deck, its analysis, every snapshot diff and the list', async () => {
    const { result, keys } = withSetup(() => useRestoreDeckSnapshotMutation())
    await result.mutateAsync({ game: 'mtg', deckId: 7, snapshotId: 3 })
    expect(mocks.restoreDeckSnapshot).toHaveBeenCalledWith('tok', 'mtg', 7, 3)
    const invalidated = keys()
    expect(invalidated).toContainEqual(['deck', 'mtg', 7])
    expect(invalidated).toContainEqual(['decks', 'mtg'])
    expect(invalidated).toContainEqual(['deck-snapshot-diff', 'mtg'])
    expect(invalidated).toContainEqual(['deck-snapshots', 'mtg', 7])
    expect(invalidated.some((key) => key?.[0] === 'deck-stats')).toBe(true)
    expect(invalidated.some((key) => key?.[0] === 'deck-legality')).toBe(true)
  })

  it('a delete drops its diff and refreshes the list', async () => {
    const { result, keys, remove } = withSetup(() => useDeleteDeckSnapshotMutation())
    await result.mutateAsync({ game: 'mtg', deckId: 7, snapshotId: 3 })
    expect(mocks.deleteDeckSnapshot).toHaveBeenCalledWith('tok', 'mtg', 7, 3)
    expect(remove).toHaveBeenCalledWith({ queryKey: ['deck-snapshot-diff', 'mtg', 7, 3] })
    expect(keys()).toEqual([['deck-snapshots', 'mtg', 7]])
  })
})
