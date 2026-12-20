import { afterEach, describe, expect, it, vi } from 'vitest'
import { defineComponent } from 'vue'
import { flushPromises, mount } from '@vue/test-utils'
import { createMemoryHistory, createRouter } from 'vue-router'
import { createPinia, setActivePinia } from 'pinia'
import { useCardNavStore } from '@/stores/cardNav'
import { makeCard } from '@/test/fixtures'
import type { BinderDetail, BinderSlot, OwnedCountsMap } from '@/lib/api'

// A public binder seen by: a visitor signed out, its owner, and a signed-in visitor whose own
// collection holds some (or none) of its printings. The overlay is that visitor's collection,
// read through the collection's batched counts seam — never a field of the public payload.

const authState = vi.hoisted(() => ({
  isAuthenticated: true,
  user: { handle: 'bob-0002' } as { handle: string | null } | null,
}))

// What the visitor's batched owned-counts read answers, and whether it has settled. The real
// seam empties the map while signed out; `calls` records the gate the view hands it.
const holdings = vi.hoisted(() => ({
  owned: {} as OwnedCountsMap,
  ready: true,
  enabled: [] as { value: boolean }[],
  ids: [] as { value: { id: string }[] }[],
}))

function slot(position: number, cardId: string, foil = false): BinderSlot {
  return {
    position,
    foil,
    card: makeCard(cardId, { name: `Card ${cardId}` }),
    price_usd: null,
    missing_from_collection: null,
  }
}

// 2×2 pages: positions 0–3 page 1, 4–7 page 2, 8–11 page 3.
const binder: BinderDetail = {
  id: 5,
  game: 'mtg',
  name: 'Trade wants',
  description: null,
  color: '#334155',
  rows: 2,
  cols: 2,
  cover_slots: 0,
  linked: false,
  is_public: true,
  handle: 'alice-0001',
  summary: {
    card_count: 4,
    value_usd: null,
    unpriced_count: 4,
    missing_count: null,
    reserved_count: null,
    reserved_value_usd: null,
    reserved_unpriced_count: null,
    fillable_count: null,
  },
  slots: [slot(0, 'a'), slot(1, 'a'), slot(4, 'b', true), slot(9, 'c')],
  reserved: [],
  created_at: '',
  updated_at: '',
}

vi.mock('@/composables/binderQueries', async () => {
  const { ref: vueRef } = await import('vue')
  return {
    usePublicBinderQuery: () => ({
      data: vueRef(binder),
      isPending: vueRef(false),
      isError: vueRef(false),
    }),
  }
})
vi.mock('@/composables/useCollection', async () => {
  const { computed: vueComputed } = await import('vue')
  return {
    useOwnedCounts: (
      _game: unknown,
      cards: { value: { id: string }[] },
      opts: { enabled: { value: boolean } },
    ) => {
      holdings.enabled.push(opts.enabled)
      holdings.ids.push(cards)
      return {
        ownership: vueComputed(() => (authState.isAuthenticated ? holdings.owned : {})),
        ready: vueComputed(() => holdings.ready),
      }
    },
  }
})
vi.mock('@/composables/useCurrency', () => ({
  useCurrency: () => ({ formatUsd: () => null }),
}))
vi.mock('@/stores/auth', () => ({ useAuthStore: () => authState }))
vi.mock('@/lib/seo', () => ({ usePageMeta: vi.fn<() => void>() }))

import PublicBinderView from '../PublicBinderView.vue'

const PassThrough = defineComponent({ template: '<div><slot /></div>' })

async function mountView() {
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [{ path: '/:pathMatch(.*)*', component: PassThrough }],
  })
  await router.push('/u/alice-0001/binders/5')
  await router.isReady()
  // The spread publishes its cards to the card modal's prev/next registry (a Pinia store).
  const pinia = createPinia()
  setActivePinia(pinia)
  const wrapper = mount(PublicBinderView, {
    props: { handle: 'alice-0001', id: '5' },
    global: { plugins: [router, pinia], stubs: { CardImage: true } },
  })
  await flushPromises()
  return { wrapper, router }
}

const chips = (wrapper: Awaited<ReturnType<typeof mountView>>['wrapper']) =>
  wrapper.findAll('[data-testid="binder-slot-owned"]').map((chip) => chip.text())

afterEach(() => {
  authState.isAuthenticated = true
  authState.user = { handle: 'bob-0002' }
  holdings.owned = {}
  holdings.ready = true
  holdings.enabled.length = 0
  holdings.ids.length = 0
})

describe('PublicBinderView ownership overlay', () => {
  it('signed out: no lookup, no line, no chips', async () => {
    authState.isAuthenticated = false
    authState.user = null
    const { wrapper } = await mountView()
    expect(holdings.enabled[0]?.value).toBe(false)
    expect(wrapper.text()).not.toContain('your collection')
    expect(wrapper.text()).not.toContain('You own')
    expect(chips(wrapper)).toEqual([])
    wrapper.unmount()
  })

  it("the owner's own binder: no lookup, no overlay", async () => {
    authState.user = { handle: 'alice-0001' }
    holdings.owned = { a: { quantity: 4, foil_quantity: 0 } }
    const { wrapper } = await mountView()
    expect(holdings.enabled[0]?.value).toBe(false)
    expect(wrapper.text()).toContain('This is your binder')
    expect(wrapper.text()).not.toContain('You own')
    wrapper.unmount()
  })

  it('a visitor sees what they own, capped per printing, and the pages it is on', async () => {
    holdings.owned = { a: { quantity: 1, foil_quantity: 0 }, b: { quantity: 2, foil_quantity: 0 } }
    const { wrapper, router } = await mountView()
    expect(holdings.enabled[0]?.value).toBe(true)
    // One id per printing, repeats folded.
    expect(holdings.ids[0]?.value.map((c) => c.id)).toEqual(['a', 'b', 'c'])

    const line = wrapper.get('[data-testid="binder-ownership"]')
    // Two slots of `a` against one copy → 1; one slot of `b` → 1.
    expect(line.text()).toContain('You own 2 of the 4 cards in this binder')
    expect(line.text()).toContain('on pages')
    const links = line.findAll('a')
    expect(links.map((a) => a.text())).toEqual(['1', '2'])
    expect(links[1]!.attributes('href')).toBe('/u/alice-0001/binders/5?page=2')

    // jsdom has no media engine: one page at a time, page 1 — slots 0 and 1, both `a`.
    expect(chips(wrapper)).toEqual([
      'You own 1: 1 non-foil, 0 foil',
      'You own 1: 1 non-foil, 0 foil',
    ])
    await links[1]!.trigger('click')
    await flushPromises()
    expect(router.currentRoute.value.query.page).toBe('2')
    // Page 2: the foil `b` slot, held only non-foil.
    expect(chips(wrapper)).toEqual(['You own 2 · non-foil: 2 non-foil, 0 foil'])
    wrapper.unmount()
  })

  it('a visitor holding none of them gets one quiet line', async () => {
    holdings.owned = { z: { quantity: 1, foil_quantity: 0 } }
    const { wrapper } = await mountView()
    expect(wrapper.text()).toContain('None of these cards are in your collection.')
    expect(wrapper.find('[data-testid="binder-ownership"]').exists()).toBe(false)
    expect(chips(wrapper)).toEqual([])
    wrapper.unmount()
  })

  it('renders nothing until the counts have loaded', async () => {
    holdings.ready = false
    holdings.owned = { a: { quantity: 1, foil_quantity: 0 } }
    const { wrapper } = await mountView()
    expect(wrapper.text()).not.toContain('You own')
    expect(wrapper.text()).not.toContain('None of these cards')
    expect(chips(wrapper)).toEqual([])
    wrapper.unmount()
  })

  it('a pocket opens its card in the modal over the binder, stepping through its cards', async () => {
    authState.isAuthenticated = false
    authState.user = null
    const { wrapper, router } = await mountView()
    // Page 1 holds slots 0 and 1 — both `a`.
    await wrapper.get('[data-testid="binder-spread"] a').trigger('click', { button: 0 })
    await flushPromises()
    const route = router.currentRoute.value
    expect(route.path).toBe('/u/alice-0001/binders/5')
    // No `:game` path param here, so the game rides along for the dialog.
    expect(route.query).toMatchObject({ card: 'a', game: 'mtg' })
    // The binder's cards in slot order, each printing once, across every page.
    const nav = useCardNavStore()
    expect(nav.locate('mtg', 'a')).toEqual({ prev: null, next: 'b', index: 0, total: 3 })
    expect(nav.locate('mtg', 'c')).toMatchObject({ prev: 'b', next: null, index: 2 })
    wrapper.unmount()
    // Torn down with the binder: no stale stepping.
    expect(nav.locate('mtg', 'a').index).toBe(-1)
  })
})
