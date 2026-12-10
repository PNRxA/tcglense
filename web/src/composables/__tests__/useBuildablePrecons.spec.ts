import { describe, expect, it, vi } from 'vitest'
import { isRef, ref } from 'vue'
import { QueryClient } from '@tanstack/vue-query'
import type { BuildableSort } from '@/lib/api'

// "What can I build" (issue #762): what the browse's ranking and the precon page's panel ask
// for, and the writes that must refresh them. `useAuthedQuery` is stood in so the options it
// is handed can be read back.
const captured = vi.hoisted(() => ({
  options: [] as {
    queryKey: unknown[]
    staleTime?: number
    enabled?: unknown
    queryFn: (token: string) => Promise<unknown>
  }[],
  listBuildablePrecons: vi.fn<(...args: unknown[]) => Promise<unknown>>(async () => ({})),
  getBuildablePrecon: vi.fn<(...args: unknown[]) => Promise<unknown>>(async () => ({})),
}))

vi.mock('@/lib/queries', async () => {
  const { ref: vueRef } = await import('vue')
  return {
    useAuthedQuery: (options: (typeof captured.options)[number]) => {
      captured.options.push(options)
      return { data: vueRef(undefined) }
    },
    useAuthedMutation: vi.fn<() => void>(),
  }
})

vi.mock('@/lib/api', async () => {
  const actual = await vi.importActual<typeof import('@/lib/api')>('@/lib/api')
  return {
    ...actual,
    listBuildablePrecons: captured.listBuildablePrecons,
    getBuildablePrecon: captured.getBuildablePrecon,
  }
})

import {
  BUILDABLE_KEY,
  useBuildablePreconQuery,
  useBuildablePreconsQuery,
} from '@/composables/useBuildablePrecons'
import { invalidateAfterCollectionAdd } from '@/composables/useDecks'

describe('useBuildablePreconsQuery', () => {
  it('keys on every browse filter as refs and passes them to the ranking read', async () => {
    captured.options = []
    const enabled = ref(true)
    useBuildablePreconsQuery(ref('mtg'), {
      page: ref(2),
      query: ref('dragons'),
      set: ref('cmm'),
      includeRelated: ref(true),
      type: ref('Commander Deck'),
      sort: ref<BuildableSort>('cost'),
      pageSize: 24,
      enabled,
    })
    const options = captured.options[0]!
    expect(options.queryKey[0]).toBe(BUILDABLE_KEY)
    expect(options.queryKey.filter(isRef)).toHaveLength(7)
    // Writes invalidate it; the stale window only spares the Analytics budget re-reads.
    expect(options.staleTime).toBeGreaterThan(0)
    expect(options.enabled).toBe(enabled)
    await options.queryFn('tok')
    expect(captured.listBuildablePrecons).toHaveBeenCalledWith('tok', 'mtg', {
      q: 'dragons',
      set: 'cmm',
      includeRelated: true,
      type: 'Commander Deck',
      sort: 'cost',
      page: 2,
      pageSize: 24,
    })
  })

  it('leaves unset filters off the read', async () => {
    captured.options = []
    useBuildablePreconsQuery(ref('mtg'), {
      page: ref(1),
      query: ref(''),
      set: ref(''),
      type: ref(''),
      sort: ref<BuildableSort>('share'),
      pageSize: 24,
    })
    await captured.options[0]!.queryFn('tok')
    expect(captured.listBuildablePrecons).toHaveBeenLastCalledWith('tok', 'mtg', {
      q: undefined,
      set: undefined,
      includeRelated: undefined,
      type: undefined,
      sort: 'share',
      page: 1,
      pageSize: 24,
    })
  })
})

describe('useBuildablePreconQuery', () => {
  it('reads one precon only while enabled, keyed under the same family', async () => {
    captured.options = []
    const open = ref(false)
    useBuildablePreconQuery(ref('mtg'), ref('eldrazi-unbound'), open)
    const options = captured.options[0]!
    expect(options.queryKey[0]).toBe(BUILDABLE_KEY)
    expect(options.enabled).toBe(open)
    await options.queryFn('tok')
    expect(captured.getBuildablePrecon).toHaveBeenCalledWith('tok', 'mtg', 'eldrazi-unbound')
  })
})

describe('invalidateAfterCollectionAdd', () => {
  it('refreshes the buildable family — adding a precon is what changes its answer', () => {
    const qc = new QueryClient()
    const invalidate = vi.spyOn(qc, 'invalidateQueries')
    invalidateAfterCollectionAdd(qc, 'mtg')
    const keys = invalidate.mock.calls.flatMap(([filters]) =>
      typeof filters === 'object' && filters !== null ? [filters.queryKey] : [],
    )
    expect(keys).toContainEqual([BUILDABLE_KEY, 'mtg'])
  })
})
