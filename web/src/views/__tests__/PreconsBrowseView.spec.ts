import { afterEach, describe, expect, it, vi } from 'vitest'
import { defineComponent, type Ref } from 'vue'
import { flushPromises, mount } from '@vue/test-utils'
import { createPinia } from 'pinia'
import { createMemoryHistory, createRouter } from 'vue-router'
import type { BuildablePrecon, PreconDeck } from '@/lib/api'
import { makeBuildablePrecon, makePreconDeck } from '@/test/fixtures'

// The precon browse's "what can I build" ranking (issue #762): two sorts that exist only for
// a signed-in reader and swap the grid's source to the authed ranking read, leaving the public
// read untouched. The reads are mocked down to the `enabled` refs the view hands them — which
// read is live is exactly what's under test.
// The auth store the view reads — made reactive by its mock, so a session resolving
// mid-test is seen.
const holder = vi.hoisted(() => ({
  auth: { sessionResolved: true, isAuthenticated: true },
}))

const reads = vi.hoisted(() => ({
  publicEnabled: null as Ref<boolean> | null,
  groupsEnabled: null as Ref<boolean> | null,
  rankedEnabled: null as Ref<boolean> | null,
  rankedSort: null as Ref<string> | null,
  rankedFilters: null as null | { query: Ref<string>; type: Ref<string>; page: Ref<number> },
  publicRows: [] as PreconDeck[],
  rankedRows: [] as BuildablePrecon[],
}))

function page<T>(data: T[]) {
  return { data, total: data.length, page: 1, page_size: 24 }
}

vi.mock('@/composables/usePrecons', async () => {
  const { computed, ref: vueRef } = await import('vue')
  const shape = (enabled: Ref<boolean>, data: () => unknown) => ({
    data: computed(() => (enabled.value ? data() : undefined)),
    isPending: computed(() => !enabled.value),
    isFetching: computed(() => false),
    isError: computed(() => false),
    isSuccess: computed(() => enabled.value),
    isPlaceholderData: computed(() => false),
  })
  return {
    PRECON_PAGE_SIZE: 24,
    PRECON_GROUP_PAGE_SIZE: 8,
    usePreconFacetsQuery: () => ({ data: vueRef({ data: { types: [], sets: [] } }) }),
    usePreconsQuery: (_game: unknown, opts: { enabled: Ref<boolean> }) => {
      reads.publicEnabled = opts.enabled
      return shape(opts.enabled, () => page(reads.publicRows))
    },
    usePreconGroupsQuery: (_game: unknown, opts: { enabled: Ref<boolean> }) => {
      reads.groupsEnabled = opts.enabled
      return shape(opts.enabled, () => page([]))
    },
  }
})

vi.mock('@/composables/useBuildablePrecons', async () => {
  const { computed } = await import('vue')
  return {
    useBuildablePreconsQuery: (
      _game: unknown,
      opts: {
        enabled: Ref<boolean>
        sort: Ref<string>
        query: Ref<string>
        type: Ref<string>
        page: Ref<number>
      },
    ) => {
      reads.rankedEnabled = opts.enabled
      reads.rankedSort = opts.sort
      reads.rankedFilters = { query: opts.query, type: opts.type, page: opts.page }
      return {
        data: computed(() => (opts.enabled.value ? page(reads.rankedRows) : undefined)),
        isPending: computed(() => !opts.enabled.value || !holder.auth.isAuthenticated),
        isFetching: computed(() => false),
        isError: computed(() => false),
        isSuccess: computed(() => opts.enabled.value),
        isPlaceholderData: computed(() => false),
      }
    },
  }
})

vi.mock('@/composables/useCatalog', async () => {
  const { ref: vueRef } = await import('vue')
  return { useGameName: () => vueRef('Magic: The Gathering') }
})
vi.mock('@/composables/useCurrency', () => ({
  useCurrency: () => ({
    formatUsd: (raw: string | null | undefined) => (raw == null ? null : `$${raw}`),
  }),
}))
vi.mock('@/stores/auth', async () => {
  const { reactive } = await import('vue')
  holder.auth = reactive(holder.auth)
  return { useAuthStore: () => holder.auth }
})
vi.mock('@/lib/seo', () => ({ usePageMeta: vi.fn<() => void>() }))

import PreconsBrowseView from '../PreconsBrowseView.vue'

const auth = holder.auth

const PassThrough = defineComponent({ template: '<div><slot /></div>' })
const Empty = defineComponent({ template: '<div />' })
const SelectItemStub = defineComponent({
  props: ['value'],
  template: '<div class="select-item" :data-value="value"><slot /></div>',
})
const TileStub = defineComponent({
  props: ['precon', 'game'],
  template: '<div class="tile"><span class="slug">{{ precon.slug }}</span><slot /></div>',
})

async function mountView(query: Record<string, string> = {}) {
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [{ path: '/:pathMatch(.*)*', component: Empty }],
  })
  await router.push({ path: '/decks/mtg/precons/all', query })
  const wrapper = mount(PreconsBrowseView, {
    props: { game: 'mtg' },
    global: {
      plugins: [router, createPinia()],
      stubs: {
        PageBreadcrumbs: Empty,
        StickySearchBar: PassThrough,
        CardSearchBox: Empty,
        Select: PassThrough,
        SelectTrigger: Empty,
        SelectValue: Empty,
        SelectContent: PassThrough,
        SelectItem: SelectItemStub,
        RadioSelectMenu: defineComponent({ template: '<div data-testid="grouping" />' }),
        CardPagination: Empty,
        UpdatingOverlay: PassThrough,
        UpdatingCue: Empty,
        LoadingRow: defineComponent({ template: '<div data-testid="loading" />' }),
        DropSection: PassThrough,
        PreconTile: TileStub,
      },
    },
  })
  await flushPromises()
  return { wrapper, router }
}

function sortValues(wrapper: Awaited<ReturnType<typeof mountView>>['wrapper']) {
  return wrapper
    .findAll('.select-item')
    .map((item) => item.attributes('data-value'))
    .filter((value) => ['released', 'name', 'price', 'share', 'cost'].includes(value ?? ''))
}

afterEach(() => {
  Object.assign(auth, { sessionResolved: true, isAuthenticated: true })
  reads.publicRows = []
  reads.rankedRows = []
})

describe('PreconsBrowseView — what can I build (issue #762)', () => {
  it('offers a signed-out visitor only the public sorts, and reads only the public grid', async () => {
    auth.isAuthenticated = false
    reads.publicRows = [makePreconDeck('a')]
    const { wrapper } = await mountView({ view: 'all' })
    expect(sortValues(wrapper)).toEqual(['released', 'name', 'price'])
    expect(reads.publicEnabled?.value).toBe(true)
    expect(reads.rankedEnabled?.value).toBe(false)
    expect(wrapper.find('[data-testid="precon-buildable"]').exists()).toBe(false)
  })

  it('reads a ranking URL as the default sort for a signed-out visitor', async () => {
    auth.isAuthenticated = false
    reads.publicRows = [makePreconDeck('a')]
    const { wrapper } = await mountView({ sort: 'share', view: 'all' })
    expect(reads.rankedEnabled?.value).toBe(false)
    expect(reads.publicEnabled?.value).toBe(true)
    expect(wrapper.findAll('.tile .slug').map((slug) => slug.text())).toEqual(['a'])
  })

  it('keeps the public browse as it was for a signed-in reader on a public sort', async () => {
    const { wrapper } = await mountView()
    expect(sortValues(wrapper)).toEqual(['released', 'name', 'price', 'share', 'cost'])
    // The all-decks default is grouped by set: the groups read, never the ranking.
    expect(reads.groupsEnabled?.value).toBe(true)
    expect(reads.rankedEnabled?.value).toBe(false)
    expect(wrapper.find('[data-testid="grouping"]').exists()).toBe(true)
    expect(wrapper.text()).not.toContain('Ranked against your collection')
  })

  it('swaps the grid to the ranking under "closest to complete"', async () => {
    reads.rankedRows = [makeBuildablePrecon('close'), makeBuildablePrecon('far', { share: 0.1 })]
    const { wrapper } = await mountView({ sort: 'share', q: 'dragons', type: 'Commander Deck' })
    expect(reads.rankedEnabled?.value).toBe(true)
    expect(reads.rankedSort?.value).toBe('share')
    // The browse's own filters ride the ranking.
    expect(reads.rankedFilters?.query.value).toBe('dragons')
    expect(reads.rankedFilters?.type.value).toBe('Commander Deck')
    // …and neither public read fires alongside it.
    expect(reads.publicEnabled?.value).toBe(false)
    expect(reads.groupsEnabled?.value).toBe(false)
    // One order across every deck: flat, no grouping menu.
    expect(wrapper.find('[data-testid="grouping"]').exists()).toBe(false)
    const tiles = wrapper.findAll('.tile')
    expect(tiles.map((tile) => tile.find('.slug').text())).toEqual(['close', 'far'])
    expect(tiles[0]!.text()).toContain('82% · 12 cards + 18 basic lands to go')
    expect(wrapper.text()).toContain('Ranked against your collection: any printing counts')
    expect(wrapper.text()).toContain('2 decks')
  })

  it('ranks by cost under "cheapest to finish"', async () => {
    await mountView({ sort: 'cost' })
    expect(reads.rankedEnabled?.value).toBe(true)
    expect(reads.rankedSort?.value).toBe('cost')
  })

  it('holds a ranking URL while the session is still restoring, without the public read', async () => {
    Object.assign(auth, { sessionResolved: false, isAuthenticated: false })
    const { wrapper } = await mountView({ sort: 'share' })
    expect(reads.rankedEnabled?.value).toBe(true)
    expect(reads.publicEnabled?.value).toBe(false)
    expect(reads.groupsEnabled?.value).toBe(false)
    expect(wrapper.find('[data-testid="loading"]').exists()).toBe(true)
  })

  it('falls back to the public grid once a restoring session resolves signed out', async () => {
    Object.assign(auth, { sessionResolved: false, isAuthenticated: false })
    await mountView({ sort: 'share', view: 'all' })
    expect(reads.rankedEnabled?.value).toBe(true)
    auth.sessionResolved = true
    await flushPromises()
    expect(reads.rankedEnabled?.value).toBe(false)
    expect(reads.publicEnabled?.value).toBe(true)
  })
})
