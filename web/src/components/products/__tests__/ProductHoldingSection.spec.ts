import { describe, it, expect, beforeEach, vi } from 'vitest'
import { ref } from 'vue'
import { mount, RouterLinkStub } from '@vue/test-utils'
import { createMemoryHistory, createRouter } from 'vue-router'
import type { CardSet, ProductHoldingSet } from '@/lib/api'
import { makeCardSet } from '@/test/fixtures'
import ProductHoldingSection from '@/components/products/ProductHoldingSection.vue'

// Drive the section off controlled query state rather than the network: the held-set list, the
// catalog set list, and the currency formatter are mocked, so the test exercises render gating and
// one tile per set (real tiles) with their link targets, not the query layer (covered by the API
// path + backend tests). The counts and View-all link live in HoldingOverview / HoldingsSection. The tiles render for real, so their names/counts/values are asserted here too.
const state = vi.hoisted(() => ({
  sets: undefined as { data: ProductHoldingSet[] } | undefined,
  catalog: { data: [] as CardSet[] },
  failed: false,
}))

vi.mock('@/composables/useCollection', () => ({
  useCollectionProductSetsQuery: () => ({
    data: ref(state.sets),
    isPending: ref(!state.sets && !state.failed),
    isError: ref(state.failed),
  }),
}))

vi.mock('@/composables/useWishlist', () => ({
  useWishlistProductSetsQuery: () => ({
    data: ref(state.sets),
    isPending: ref(!state.sets && !state.failed),
    isError: ref(state.failed),
  }),
}))

// Public (handle-keyed) mode reads the same controlled state as the authed surfaces.
vi.mock('@/composables/usePublicCollection', () => ({
  usePublicCollectionProductSetsQuery: () => ({
    data: ref(state.sets),
    isPending: ref(!state.sets && !state.failed),
    isError: ref(state.failed),
  }),
}))

vi.mock('@/composables/useCatalog', () => ({
  useSetsQuery: () => ({ data: ref(state.catalog) }),
}))

// A deterministic money formatter: USD passthrough, null-in → null-out (so the value stat hides).
vi.mock('@/composables/useCurrency', () => ({
  useCurrency: () => ({
    formatUsd: (raw: string | null | undefined) => (raw == null ? null : `$${raw}`),
  }),
}))

function makeProductSet(
  code: string,
  name: string | null,
  over: Partial<ProductHoldingSet> = {},
): ProductHoldingSet {
  return { code, name, unique_products: 1, total_products: 1, total_value_usd: null, ...over }
}

function mountSection(list: 'collection' | 'wishlist' = 'wishlist', handle?: string) {
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [{ path: '/:pathMatch(.*)*', component: { template: '<div />' } }],
  })
  // Public mode is selected by passing `handle` (no `list`); authed by `list`.
  const props: { game: string; list?: 'collection' | 'wishlist'; handle?: string } = handle
    ? { game: 'mtg', handle }
    : { game: 'mtg', list }
  return mount(ProductHoldingSection, {
    props,
    slots: { empty: '<p>None held</p>' },
    global: { plugins: [router], stubs: { RouterLink: RouterLinkStub } },
  })
}

type Wrapper = ReturnType<typeof mountSection>

/** The set tiles. */
function tileLinks(wrapper: Wrapper) {
  return wrapper
    .findAllComponents(RouterLinkStub)
    .filter((link) => String(link.props('to')).includes('/products/sets/'))
}

beforeEach(() => {
  state.sets = undefined
  state.failed = false
  state.catalog = { data: [] }
})

describe('ProductHoldingSection', () => {
  it('renders nothing while the sets query is undefined', () => {
    state.sets = undefined
    expect(mountSection().find('section').exists()).toBe(false)
  })

  it('hands over to the empty slot when the surface holds no sealed products', () => {
    state.sets = { data: [] }
    const wrapper = mountSection()
    expect(wrapper.find('section').exists()).toBe(false)
    expect(wrapper.text()).toBe('None held')
  })

  it('says nothing about being empty while loading', () => {
    expect(mountSection().text()).not.toContain('None held')
  })

  it('reports a failed read, on every surface', () => {
    state.failed = true
    for (const wrapper of [mountSection('collection'), mountSection('collection', 'alice-0001')]) {
      expect(wrapper.text()).toBe("Couldn't load sealed products. Please retry.")
    }
  })

  it('keeps its tiles when a background refetch fails', () => {
    state.sets = { data: [makeProductSet('aaa', 'Alpha')] }
    state.failed = true
    const wrapper = mountSection()
    expect(tileLinks(wrapper)).toHaveLength(1)
    expect(wrapper.text()).not.toContain("Couldn't load")
  })

  it('renders one tile per set in server order, linking each to the set-scoped list', () => {
    state.sets = {
      data: [
        makeProductSet('aaa', 'Alpha'),
        makeProductSet('bbb', 'Beta'),
        makeProductSet('ccc', 'Gamma'),
      ],
    }
    const wrapper = mountSection('collection')

    const links = tileLinks(wrapper)
    expect(links.map((link) => link.find('p.font-medium').text())).toEqual([
      'Alpha',
      'Beta',
      'Gamma',
    ])
    expect(links.map((link) => link.props('to'))).toEqual([
      '/collection/mtg/products/sets/aaa',
      '/collection/mtg/products/sets/bbb',
      '/collection/mtg/products/sets/ccc',
    ])
  })

  it('links tiles under the wishlist surface for a wish list', () => {
    state.sets = { data: [makeProductSet('aaa', 'Alpha')] }
    const wrapper = mountSection('wishlist')
    expect(tileLinks(wrapper)[0]!.props('to')).toBe('/wishlist/mtg/products/sets/aaa')
  })

  it('links tiles under the public handle in public mode', () => {
    state.sets = { data: [makeProductSet('aaa', 'Alpha')] }
    const wrapper = mountSection('collection', 'alice-0001')
    expect(tileLinks(wrapper)[0]!.props('to')).toBe('/u/alice-0001/mtg/products/sets/aaa')
  })

  it("shows each tile's name, product count, and value", () => {
    state.sets = {
      data: [
        makeProductSet('abc', 'ABC Set', {
          unique_products: 3,
          total_products: 3,
          total_value_usd: '12.50',
        }),
      ],
    }
    const tile = tileLinks(mountSection())[0]!
    expect(tile.text()).toContain('ABC Set')
    expect(tile.text()).toContain('3 products')
    expect(tile.text()).toContain('$12.50')
  })

  it('falls back to the upper-cased code when a set has no catalog name', () => {
    state.sets = { data: [makeProductSet('xyz', null)] }
    const tile = tileLinks(mountSection())[0]!
    expect(tile.find('p.font-medium').text()).toBe('XYZ')
  })

  it('resolves the catalog set for the tile icon + release date', () => {
    state.sets = { data: [makeProductSet('blb', 'Bloomburrow')] }
    state.catalog = {
      data: [
        makeCardSet('blb', {
          released_at: '2024-08-02',
          icon_svg_uri: 'https://example.test/blb.svg',
        }),
      ],
    }
    const tile = tileLinks(mountSection())[0]!
    // The release date (year) and the icon both ride along from the resolved catalog set.
    expect(tile.text()).toContain('2024')
    expect(tile.find('img').exists()).toBe(true)
  })
})
