import { afterEach, describe, expect, it, vi } from 'vitest'
import { defineComponent, h, nextTick, ref } from 'vue'
import { mount } from '@vue/test-utils'
import { createMemoryHistory, createRouter, type Router } from 'vue-router'
import { useBinderPages } from '@/composables/useBinderPages'
import { COVER_PAGE } from '@/lib/binderPages'

// The page-turning engine with a front cover: a binder with one opens on it (no `?page=`), it
// is a view of its own before page 1 — alone even on the wide two-page layout — prev from the
// first spread returns to it, and the link says `?page=cover` / an explicit `?page=1`. A
// coverless binder's URLs are unchanged, and `?page=cover` there falls back to page 1.

function stubWidth(width: number) {
  vi.stubGlobal(
    'matchMedia',
    vi.fn<(q: string) => MediaQueryList>(
      (query) =>
        ({
          matches: width >= Number(/min-width: (\d+)px/.exec(query)?.[1]),
          addEventListener: () => {},
          removeEventListener: () => {},
        }) as unknown as MediaQueryList,
    ),
  )
}

const mounted: { unmount: () => void }[] = []
afterEach(() => {
  // Unmount, so an earlier binder's arrow-key listener can't turn a later one's pages.
  for (const w of mounted.splice(0)) w.unmount()
  vi.unstubAllGlobals()
})

async function setup(opts: {
  at?: string
  coverSlots?: number
  positions?: number[]
  wide?: boolean
  width?: number
  reach?: number | null
}) {
  stubWidth(opts.width ?? (opts.wide ? 1920 : 390))
  const router: Router = createRouter({
    history: createMemoryHistory(),
    routes: [{ path: '/:p(.*)*', component: { template: '<div />' } }],
  })
  await router.push(opts.at ?? '/b')
  await router.isReady()
  const coverSlots = ref(opts.coverSlots ?? 0)
  const reach = ref<number | null>(opts.reach ?? null)
  let pages!: ReturnType<typeof useBinderPages>
  const wrapper = mount(
    defineComponent({
      setup() {
        pages = useBinderPages({
          rows: ref(3),
          cols: ref(3),
          coverSlots,
          // Cards up to page 3 (slot 20), so four pages are offered.
          positions: ref(opts.positions ?? [0, 20]),
          reach,
        })
        return () => h('div')
      },
    }),
    { global: { plugins: [router] } },
  )
  mounted.push(wrapper)
  const settle = async () => {
    await nextTick()
    await router.isReady()
    await new Promise((r) => setTimeout(r))
  }
  return { pages, router, coverSlots, reach, settle }
}

describe('useBinderPages with a cover', () => {
  it('opens on the cover with no ?page=, shown alone', async () => {
    const { pages } = await setup({ coverSlots: 2, wide: true })
    expect(pages.onCover.value).toBe(true)
    expect(pages.start.value).toBe(COVER_PAGE)
    expect(pages.visible.value).toEqual([])
    expect(pages.label.value).toBe('Cover')
    expect(pages.canPrev.value).toBe(false)
    expect(pages.canNext.value).toBe(true)
  })

  it('turns cover → pages 1–2 → cover on the wide layout, syncing the link', async () => {
    const { pages, router, settle } = await setup({ coverSlots: 2, wide: true })
    pages.next()
    await settle()
    expect(pages.onCover.value).toBe(false)
    expect(pages.visible.value.map((l) => l.page)).toEqual([0, 1])
    expect(pages.label.value).toBe('Pages 1–2 of 4')
    // Page 1 of a covered binder is an explicit ?page=1.
    expect(router.currentRoute.value.query.page).toBe('1')
    pages.next()
    await settle()
    expect(pages.visible.value.map((l) => l.page)).toEqual([2, 3])
    expect(router.currentRoute.value.query.page).toBe('3')
    pages.prev()
    pages.prev()
    await settle()
    expect(pages.onCover.value).toBe(true)
    expect(router.currentRoute.value.query.page).toBeUndefined()
  })

  it('narrow: cover, then one page at a time; the arrow keys turn too', async () => {
    const { pages, settle } = await setup({ coverSlots: 1 })
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight' }))
    await settle()
    expect(pages.visible.value.map((l) => l.page)).toEqual([0])
    expect(pages.label.value).toBe('Page 1 of 4')
    expect(pages.canPrev.value).toBe(true)
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowLeft' }))
    await settle()
    expect(pages.onCover.value).toBe(true)
  })

  it('deep links: ?page=cover, ?page=1, and following a later ?page=cover', async () => {
    const cover = await setup({ coverSlots: 3, at: '/b?page=cover' })
    expect(cover.pages.onCover.value).toBe(true)
    const first = await setup({ coverSlots: 3, at: '/b?page=1' })
    expect(first.pages.onCover.value).toBe(false)
    expect(first.pages.start.value).toBe(0)
    await first.router.replace('/b?page=cover')
    await first.settle()
    expect(first.pages.onCover.value).toBe(true)
  })

  it('a coverless binder: unchanged URLs, ?page=cover falls back to page 1', async () => {
    const plain = await setup({})
    expect(plain.pages.onCover.value).toBe(false)
    expect(plain.pages.start.value).toBe(0)
    expect(plain.pages.canPrev.value).toBe(false)
    expect(plain.pages.label.value).toBe('Page 1 of 4')
    plain.pages.next()
    await plain.settle()
    expect(plain.router.currentRoute.value.query.page).toBe('2')
    plain.pages.prev()
    await plain.settle()
    expect(plain.router.currentRoute.value.query.page).toBeUndefined()
    const fallback = await setup({ at: '/b?page=cover' })
    expect(fallback.pages.onCover.value).toBe(false)
    expect(fallback.pages.start.value).toBe(0)
  })

  it('a cover removed while open falls back to page 1', async () => {
    const { pages, coverSlots, settle } = await setup({ coverSlots: 2 })
    expect(pages.onCover.value).toBe(true)
    coverSlots.value = 0
    await settle()
    expect(pages.onCover.value).toBe(false)
    expect(pages.start.value).toBe(0)
    expect(pages.label.value).toBe('Page 1 of 4')
  })
})

describe('useBinderPages reach (a landing spot being picked)', () => {
  it('offers the pages up to the furthest landing, then falls back when it ends', async () => {
    const { pages, router, reach, settle } = await setup({})
    expect(pages.count.value).toBe(4)
    // A shift may land as far as slot 80 (page 9): the pages up to it can be turned to.
    reach.value = 80
    expect(pages.count.value).toBe(9)
    for (let i = 0; i < 8; i++) pages.next()
    await settle()
    expect(pages.start.value).toBe(8)
    expect(pages.canNext.value).toBe(false)
    expect(pages.label.value).toBe('Page 9 of 9')
    expect(router.currentRoute.value.query.page).toBe('9')
    // Picking over: back to the usual pages, the open one clamped to the last.
    reach.value = null
    await settle()
    expect(pages.count.value).toBe(4)
    expect(pages.start.value).toBe(3)
    expect(router.currentRoute.value.query.page).toBe('4')
  })

  it('never reaches past the binder', async () => {
    const { pages, reach } = await setup({})
    reach.value = 5000
    expect(pages.count.value).toBe(120)
    // A reach inside the usual pages changes nothing.
    reach.value = 3
    expect(pages.count.value).toBe(4)
  })
})

describe('useBinderPages two-page threshold', () => {
  // The labelled sidebar takes 232px from 1024px up, so two pages wait for a wider window.
  it.each([
    [1024, 1],
    [1279, 1],
    [1280, 2],
  ])('at %ipx shows %i page(s)', async (width, pages) => {
    const engine = await setup({ width })
    expect(engine.pages.visible.value).toHaveLength(pages)
  })
})
