import { afterEach, describe, expect, it, vi } from 'vitest'
import { defineComponent, type Ref } from 'vue'
import { flushPromises, mount } from '@vue/test-utils'
import { createPinia } from 'pinia'
import { createMemoryHistory, createRouter } from 'vue-router'
import { makeCard } from '@/test/fixtures'
import type { CollectionEntry, CollectionPage } from '@/lib/api'

// What the mocked public list hook answers, and the reactive arguments it was last called with
// — so a test can assert both what the binder renders and what it asked the API for.
const listState = vi.hoisted(() => ({
  page: null as CollectionPage | null,
  error: null as unknown,
  args: null as null | {
    handle: Ref<string>
    page: Ref<number>
    sort: Ref<string>
    pageSize: Ref<number> | undefined
  },
}))

vi.mock('@/composables/usePublicCollection', async () => {
  const { computed, ref: vueRef } = await import('vue')
  return {
    usePublicCollectionQuery: (
      handle: Ref<string>,
      _game: Ref<string>,
      page: Ref<number>,
      _query: Ref<string>,
      sort: Ref<string>,
      _set: unknown,
      opts: { pageSize?: Ref<number> } = {},
    ) => {
      listState.args = { handle, page, sort, pageSize: opts.pageSize }
      // The rows of the requested page, like the API slicing its result set.
      const data = computed(() => {
        if (!listState.page) return undefined
        const size = opts.pageSize?.value ?? 60
        const start = (page.value - 1) * size
        return { ...listState.page, data: listState.page.data.slice(start, start + size) }
      })
      return {
        data,
        error: vueRef(listState.error),
        isPending: vueRef(false),
        isError: vueRef(listState.error !== null),
        isSuccess: vueRef(listState.error === null),
        isFetching: vueRef(false),
        isPlaceholderData: vueRef(false),
      }
    },
  }
})

vi.mock('@/composables/useCatalog', async () => {
  const { computed } = await import('vue')
  return { useGameName: () => computed(() => 'Magic') }
})

vi.mock('@/lib/seo', () => ({ usePageMeta: vi.fn<() => void>() }))

import { ApiError } from '@/lib/api'
import PublicCollectionBinderView from '../PublicCollectionBinderView.vue'

const PassThrough = defineComponent({ template: '<div><slot /></div>' })

function entry(id: string, quantity: number, foil = 0): CollectionEntry {
  return { card: makeCard(id, { name: `Card ${id}` }), quantity, foil_quantity: foil }
}

async function mountAt(path: string) {
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [{ path: '/:pathMatch(.*)*', component: PassThrough }],
  })
  await router.push(path)
  const wrapper = mount(PublicCollectionBinderView, {
    props: { handle: 'alice-0001', game: 'mtg' },
    global: { plugins: [router, createPinia()], stubs: { CardImage: true } },
  })
  await flushPromises()
  return { wrapper, router }
}

afterEach(() => {
  listState.page = null
  listState.error = null
  listState.args = null
})

describe('PublicCollectionBinderView', () => {
  it('lays the public list out as a 9-pocket page in the URL’s order, empty sleeves padding it', async () => {
    // 12 held printings → two binder pages; page 1 holds the first nine.
    const rows = [entry('a', 3), entry('b', 1, 2), entry('c', 1)]
    for (let i = 0; i < 9; i++) rows.push(entry(`x${i}`, 1))
    listState.page = { data: rows, page: 1, page_size: 9, total: rows.length, has_more: true }

    const { wrapper } = await mountAt('/u/alice-0001/mtg/binder?sort=color')

    // Without matchMedia (jsdom) the binder is one-up: one page of nine pockets of 9 rows.
    expect(listState.args?.handle.value).toBe('alice-0001')
    expect(listState.args?.sort.value).toBe('wubrg:asc')
    expect(listState.args?.pageSize?.value).toBe(9)
    expect(listState.args?.page.value).toBe(1)
    expect(wrapper.findAll('[data-testid="binder-page"]')).toHaveLength(1)
    expect(wrapper.findAll('[data-testid="binder-pocket"]')).toHaveLength(9)
    expect(wrapper.text()).toContain('Page 1 of 2')
    expect(wrapper.text()).toContain("alice's Magic binder")

    // One pocket per held printing; the ×N chip only past one copy (3 regular; 1 + 2 foil),
    // and the foil chip on the printing with foil copies.
    const quantities = wrapper.findAll('[data-testid="binder-quantity"]').map((q) => q.text())
    expect(quantities).toEqual(['×3', '×3'])
    expect(wrapper.findAll('[data-testid="binder-foil"]')).toHaveLength(1)
    // Each pocket links to its card page.
    expect(wrapper.find('a[href="/cards/mtg/cards/a"]').exists()).toBe(true)
    wrapper.unmount()
  })

  it('turns the page into the URL, and the last page pads with empty sleeves', async () => {
    const rows = Array.from({ length: 12 }, (_, i) => entry(`c${i}`, 1))
    listState.page = { data: rows, page: 1, page_size: 9, total: rows.length, has_more: true }

    const { wrapper, router } = await mountAt('/u/alice-0001/mtg/binder')
    const next = wrapper.find('button[aria-label="Next page"]')
    await next.trigger('click')
    await flushPromises()

    expect(router.currentRoute.value.query.page).toBe('2')
    expect(listState.args?.page.value).toBe(2)
    expect(wrapper.text()).toContain('Page 2 of 2')
    // Three cards on the last page, six empty sleeves (no link inside).
    const pockets = wrapper.findAll('[data-testid="binder-pocket"]')
    expect(pockets).toHaveLength(9)
    expect(pockets.filter((p) => p.find('a').exists())).toHaveLength(3)
    expect(wrapper.find('button[aria-label="Next page"]').attributes('disabled')).toBeDefined()

    // The arrow keys turn back.
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowLeft' }))
    await flushPromises()
    expect(router.currentRoute.value.query.page).toBeUndefined()
    wrapper.unmount()
  })

  it('switches order from the toggle, restarting at page 1', async () => {
    const rows = Array.from({ length: 20 }, (_, i) => entry(`c${i}`, 1))
    listState.page = { data: rows, page: 1, page_size: 9, total: rows.length, has_more: true }

    const { wrapper, router } = await mountAt('/u/alice-0001/mtg/binder?page=2')
    const colour = wrapper.findAll('button').find((b) => b.text() === 'Colour')
    await colour!.trigger('click')
    await flushPromises()

    expect(router.currentRoute.value.query).toEqual({ sort: 'color' })
    expect(listState.args?.sort.value).toBe('wubrg:asc')
    wrapper.unmount()
  })

  it('renders a private or unknown collection as not found', async () => {
    listState.error = new ApiError('not found', 404)

    const { wrapper } = await mountAt('/u/alice-0001/mtg/binder')
    expect(wrapper.text()).toContain('Collection not found')
    expect(wrapper.find('[data-testid="binder"]').exists()).toBe(false)
    wrapper.unmount()
  })
})
