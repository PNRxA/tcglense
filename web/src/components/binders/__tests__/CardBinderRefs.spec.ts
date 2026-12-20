import { describe, expect, it, vi } from 'vitest'
import { nextTick, reactive, type Ref } from 'vue'
import { mount } from '@vue/test-utils'
import { createMemoryHistory, createRouter } from 'vue-router'
import type { CardBinderRef } from '@/lib/api'
import CardBinderRefs from '../CardBinderRefs.vue'

// The card page's "In your binders": nothing signed out or when no binder holds the
// printing; otherwise one link per binder with its copies by finish and the pages they sit
// on (derived from positions and the binder's shape), linking to the first such page.
const h = vi.hoisted(() => ({
  auth: null as unknown as { isAuthenticated: boolean },
  data: null as unknown as Ref<{ data: CardBinderRef[] } | undefined>,
}))
vi.mock('@/stores/auth', () => {
  h.auth = reactive({ isAuthenticated: true })
  return { useAuthStore: () => h.auth }
})
vi.mock('@/composables/binderQueries', async () => {
  const { ref } = await import('vue')
  h.data = ref<{ data: CardBinderRef[] } | undefined>(undefined)
  return { useBindersContainingQuery: () => ({ data: h.data }) }
})

function ref_(over: Partial<CardBinderRef>): CardBinderRef {
  return {
    binder_id: 5,
    name: 'Trades',
    color: '#0f766e',
    rows: 3,
    cols: 3,
    cover_slots: 0,
    linked: true,
    is_public: false,
    quantity: 2,
    foil_quantity: 1,
    positions: [10, 3, 30],
    ...over,
  }
}

async function render() {
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [{ path: '/:p(.*)*', component: { template: '<div />' } }],
  })
  const wrapper = mount(CardBinderRefs, {
    props: { game: 'mtg', id: 'sol' },
    global: { plugins: [router] },
  })
  await router.isReady()
  return wrapper
}

describe('CardBinderRefs', () => {
  it('renders nothing while empty or signed out', async () => {
    h.data.value = { data: [] }
    expect((await render()).find('section').exists()).toBe(false)
    h.data.value = { data: [ref_({})] }
    h.auth.isAuthenticated = false
    expect((await render()).find('section').exists()).toBe(false)
    h.auth.isAuthenticated = true
  })

  it('names each binder with copies, finish and pages, linking to the first page', async () => {
    h.data.value = {
      data: [
        ref_({}),
        ref_({ binder_id: 6, name: 'Bulk', positions: [0], foil_quantity: 0, quantity: 1 }),
      ],
    }
    const wrapper = await render()
    await nextTick()
    const links = wrapper.findAll('a')
    expect(links).toHaveLength(2)
    expect(links[0]!.text()).toContain('Trades')
    expect(links[0]!.text()).toContain('×2')
    expect(links[0]!.text()).toContain('1 foil')
    expect(links[0]!.text()).toContain('pages 1, 2, 4')
    expect(links[0]!.attributes('href')).toBe('/binders/mtg/5')
    expect(links[1]!.text()).toContain('page 1')
    expect(links[1]!.text()).not.toContain('foil')
  })

  it('links to a later page with ?page=', async () => {
    h.data.value = { data: [ref_({ positions: [20] })] }
    const wrapper = await render()
    expect(wrapper.get('a').attributes('href')).toBe('/binders/mtg/5?page=3')
  })

  it('names the cover and links to it — or to an explicit page 1 on a covered binder', async () => {
    h.data.value = {
      data: [
        ref_({ positions: [-1, 20, 40], cover_slots: 2 }),
        ref_({ binder_id: 6, positions: [3], cover_slots: 2 }),
        ref_({ binder_id: 7, positions: [-2], cover_slots: 2 }),
      ],
    }
    const wrapper = await render()
    const links = wrapper.findAll('a')
    expect(links[0]!.text()).toContain('cover, pages 3, 5')
    // The cover is the binder's landing view: a bare link.
    expect(links[0]!.attributes('href')).toBe('/binders/mtg/5')
    expect(links[1]!.text()).toContain('page 1')
    expect(links[1]!.attributes('href')).toBe('/binders/mtg/6?page=1')
    expect(links[2]!.text()).toMatch(/· cover$/)
  })
})
