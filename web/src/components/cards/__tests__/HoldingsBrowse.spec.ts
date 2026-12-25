import { beforeEach, describe, expect, it } from 'vitest'
import { mount } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'
import { computed, defineComponent, ref } from 'vue'
import HoldingsBrowse from '../HoldingsBrowse.vue'
import type { HoldingsBrowse as Engine } from '@/composables/useHoldingsBrowse'
import { EMPTY_COPIES_FILTER } from '@/lib/holdingsFilter'

// The one template behind the four holding browse views. The engine is faked: what's under test
// is which grid each mode renders and what the surface props thread through to it.
const counts = { a: { quantity: 1, foil_quantity: 0 } }

function makeEngine(over: Record<string, unknown> = {}) {
  const calls: unknown[][] = []
  const verb =
    (name: string) =>
    (...args: unknown[]) =>
      calls.push([name, ...args])
  const values: Record<string, unknown> = {
    game: 'mtg',
    code: 'dmb',
    setCode: 'dmb',
    scoped: true,
    gameName: 'Magic',
    showGhosts: false,
    relatedCount: 0,
    hasRelated: false,
    includeRelated: false,
    groupMode: null,
    grouped: false,
    groupLabel: 'By drop',
    setsWord: 'sets',
    scopeBarProps: {},
    heading: 'Dummy Base Set',
    pageSize: 60,
    query: '',
    sortOptions: [{ value: 'recent:desc', label: 'Recent' }],
    entries: [{ card: { id: 'a' } }],
    groups: [],
    ghostCards: [{ id: 'a' }],
    ghostGroups: [],
    ownership: counts,
    ownershipReady: true,
    ownedMarks: undefined,
    collectionCounts: undefined,
    wishlistCounts: undefined,
    wishlistReady: false,
    copiesFilter: EMPTY_COPIES_FILTER,
    leavingActive: false,
    heldFilterLabel: null,
    scopeTotalValue: '$12.00',
    scopeBulkValue: '$3.00',
    scopeCopiesLabel: '4 copies',
    total: 1,
    listPending: false,
    listIsError: false,
    searchError: null,
    updating: false,
    hasCards: true,
    listIsFetching: false,
    countLabel: '1/81 owned',
    searchPlaceholder: 'Search',
    loadingLabel: 'Loading…',
    errorMessage: 'Broken',
    ...over,
  }
  const engine: Record<string, unknown> = Object.fromEntries(
    Object.entries(values).map(([key, value]) => [key, computed(() => value)]),
  )
  engine.page = ref(1)
  engine.searchInput = ref('')
  engine.sort = ref('recent:desc')
  for (const name of [
    'setShowGhosts',
    'setIncludeRelated',
    'viewSingleSet',
    'setGroupView',
    'setCopies',
    'clearCopies',
    'clearLeaving',
  ])
    engine[name] = verb(name)
  return { engine: engine as unknown as Engine, calls }
}

const Grid = (name: string) =>
  defineComponent({
    props: {
      list: String,
      readonly: Boolean,
      entries: Array,
      cards: Array,
      ownership: Object,
      ghostUnowned: Boolean,
      collectionCounts: Object,
      wishlist: Object,
    },
    template: `<div class="${name}" />`,
  })
const CollectionGrid = Grid('held-grid')
const CardGrid = Grid('ghost-grid')

function mountBrowse(over: Record<string, unknown> = {}, props: Record<string, unknown> = {}) {
  const { engine, calls } = makeEngine(over)
  const wrapper = mount(HoldingsBrowse, {
    props: { browse: engine, title: 'Dummy Base Set', ...props },
    slots: { empty: 'You own nothing here.', actions: '<button class="export" />' },
    global: { stubs: { CollectionGrid, CardGrid } },
  })
  return { wrapper, calls }
}

beforeEach(() => {
  localStorage.clear()
  setActivePinia(createPinia())
})

describe('HoldingsBrowse', () => {
  it('lists the held entries, with the scope figures and the count line', () => {
    const { wrapper } = mountBrowse({}, { showBulk: true })
    expect(wrapper.find('.held-grid').exists()).toBe(true)
    expect(wrapper.find('.ghost-grid').exists()).toBe(false)
    expect(wrapper.text()).toContain('1/81 owned')
    expect(wrapper.text()).toContain('4 copies')
    expect(wrapper.text()).toContain('Total $12.00')
    expect(wrapper.text()).toContain('Bulk $3.00')
    expect(wrapper.find('.export').exists()).toBe(true)
  })

  it('threads the wish list through, and never names a bulk slice there', () => {
    const { wrapper } = mountBrowse(
      { collectionCounts: counts, wishlistCounts: counts },
      { list: 'wishlist' },
    )
    const grid = wrapper.getComponent(CollectionGrid)
    expect(grid.props()).toMatchObject({
      list: 'wishlist',
      collectionCounts: counts,
      wishlist: counts,
      readonly: false,
    })
    expect(wrapper.text()).not.toContain('Bulk')
  })

  it('renders every grid shape read-only on a public page', () => {
    const group = { slug: 's', title: 'Drop', card_count: 1, cards: [] }
    for (const over of [
      {},
      { showGhosts: true },
      { grouped: true, groups: [group] },
      { grouped: true, showGhosts: true, ghostGroups: [group] },
    ]) {
      const { wrapper } = mountBrowse(over, { readonly: true })
      const grid = wrapper.findComponent(
        (over as { showGhosts?: boolean }).showGhosts ? CardGrid : CollectionGrid,
      )
      expect(grid.props('readonly')).toBe(true)
    }
  })

  it('dims unheld ghosts only once the counts are in, and drops the copies filter', () => {
    const { wrapper } = mountBrowse({ showGhosts: true, ownershipReady: false })
    expect(wrapper.getComponent(CardGrid).props('ghostUnowned')).toBe(false)
    expect(wrapper.text()).not.toContain('Copies')
    const ready = mountBrowse({ showGhosts: true }).wrapper
    expect(ready.getComponent(CardGrid).props('ghostUnowned')).toBe(true)
  })

  it('offers the full list from an empty holding, but names a filter that matched nothing', async () => {
    const empty = mountBrowse({ hasCards: false, total: 0 }, { revealLabel: 'Show all cards' })
    expect(empty.wrapper.text()).toContain('You own nothing here.')
    await empty.wrapper
      .findAll('button')
      .find((b) => b.text() === 'Show all cards')!
      .trigger('click')
    expect(empty.calls).toEqual([['setShowGhosts', true]])

    const filtered = mountBrowse({
      hasCards: false,
      heldFilterLabel: 'with 5 or more copies',
    }).wrapper
    expect(filtered.text()).toContain('No cards with 5 or more copies.')
    expect(filtered.text()).not.toContain('You own nothing here.')

    const searched = mountBrowse({ hasCards: false, query: 'zzz' }).wrapper
    expect(searched.text()).toContain('No cards match “zzz”.')
  })

  it('marks an active leaving-Standard filter and takes it off', async () => {
    const remove = '[aria-label="Remove the Leaving Standard filter"]'
    expect(mountBrowse().wrapper.find(remove).exists()).toBe(false)
    const { wrapper, calls } = mountBrowse({
      hasCards: false,
      leavingActive: true,
      heldFilterLabel: 'leaving Standard',
    })
    expect(wrapper.text()).toContain('No cards leaving Standard.')
    await wrapper.get(remove).trigger('click')
    expect(calls).toHaveLength(1)
    expect(calls[0]![0]).toBe('clearLeaving')
  })

  it('shows a bad search in place of the grid', () => {
    const { wrapper } = mountBrowse({ listIsError: true, searchError: 'Unknown filter' })
    expect(wrapper.text()).toContain('Unknown filter')
    expect(wrapper.find('.held-grid').exists()).toBe(false)
  })
})
