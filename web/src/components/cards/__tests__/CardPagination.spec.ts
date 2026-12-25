import { describe, it, expect, vi } from 'vitest'
import { mount } from '@vue/test-utils'
import { createMemoryHistory, createRouter } from 'vue-router'
import CardPagination from '../CardPagination.vue'

// The shared prev/next pager: it hides on a single page, clamps at the ends, and — issue #223
// — swaps both buttons' chevrons for a spinner and disables them while the next page loads,
// then restores them once the load resolves.
function mountPagination(
  props: {
    page?: number
    pageSize?: number
    total?: number
    loading?: boolean
    scrollTarget?: HTMLElement | null
  } = {},
) {
  return mount(CardPagination, {
    props: {
      page: props.page ?? 1,
      pageSize: props.pageSize ?? 60,
      total: props.total ?? 300, // 5 pages by default
      ...(props.loading !== undefined ? { loading: props.loading } : {}),
      ...(props.scrollTarget !== undefined ? { scrollTarget: props.scrollTarget } : {}),
    },
  })
}

const prev = (wrapper: ReturnType<typeof mountPagination>) => wrapper.findAll('button')[0]!
const next = (wrapper: ReturnType<typeof mountPagination>) => wrapper.findAll('button')[1]!

describe('CardPagination', () => {
  it('renders nothing when there is only one page', () => {
    const wrapper = mountPagination({ total: 40, pageSize: 60 })
    expect(wrapper.find('button').exists()).toBe(false)
  })

  it('emits the previous page when Prev is clicked', async () => {
    const wrapper = mountPagination({ page: 3 })
    await prev(wrapper).trigger('click')
    expect(wrapper.emitted('update:page')).toEqual([[2]])
  })

  it('emits the next page when Next is clicked', async () => {
    const wrapper = mountPagination({ page: 3 })
    await next(wrapper).trigger('click')
    expect(wrapper.emitted('update:page')).toEqual([[4]])
  })

  it('disables Prev on the first page and Next on the last', () => {
    const first = mountPagination({ page: 1 })
    expect(prev(first).attributes('disabled')).toBeDefined()
    expect(next(first).attributes('disabled')).toBeUndefined()
    const last = mountPagination({ page: 5 })
    expect(prev(last).attributes('disabled')).toBeUndefined()
    expect(next(last).attributes('disabled')).toBeDefined()
  })

  it('scrolls its section top into view on a page change (#258)', async () => {
    const scrollIntoView = vi.fn<() => void>()
    const target = { scrollIntoView } as unknown as HTMLElement
    const wrapper = mountPagination({ page: 2, scrollTarget: target })
    await next(wrapper).trigger('click')
    expect(wrapper.emitted('update:page')).toEqual([[3]])
    expect(scrollIntoView).toHaveBeenCalledTimes(1)
    // Aligns the section's top edge with the top of the viewport, gliding by default.
    expect(scrollIntoView).toHaveBeenCalledWith(
      expect.objectContaining({ behavior: 'smooth', block: 'start' }),
    )
  })

  it('jumps without animation when the user prefers reduced motion (#258)', async () => {
    // jsdom has no matchMedia; stub it to report the reduced-motion preference.
    vi.stubGlobal('matchMedia', vi.fn().mockReturnValue({ matches: true }))
    try {
      const scrollIntoView = vi.fn<() => void>()
      const wrapper = mountPagination({
        page: 2,
        scrollTarget: { scrollIntoView } as unknown as HTMLElement,
      })
      await next(wrapper).trigger('click')
      expect(scrollIntoView).toHaveBeenCalledWith(
        expect.objectContaining({ behavior: 'auto', block: 'start' }),
      )
    } finally {
      vi.unstubAllGlobals()
    }
  })

  it('scrolls on Prev too, and is a no-op (not a throw) without a scrollTarget (#258)', async () => {
    const scrollIntoView = vi.fn<() => void>()
    const withTarget = mountPagination({
      page: 3,
      scrollTarget: { scrollIntoView } as unknown as HTMLElement,
    })
    await prev(withTarget).trigger('click')
    expect(scrollIntoView).toHaveBeenCalledTimes(1)
    // No target wired: paging still works and nothing throws.
    const without = mountPagination({ page: 3 })
    await next(without).trigger('click')
    expect(without.emitted('update:page')).toEqual([[4]])
  })

  it('spins and disables both buttons while a page loads, then restores them (#223)', async () => {
    const wrapper = mountPagination({ page: 3 })
    // Not loading → chevrons, no spinner.
    expect(wrapper.find('.animate-spin').exists()).toBe(false)
    // Loading → both buttons show a spinner and disable (so a page can't be double-requested).
    await wrapper.setProps({ loading: true })
    expect(prev(wrapper).find('.animate-spin').exists()).toBe(true)
    expect(next(wrapper).find('.animate-spin').exists()).toBe(true)
    expect(prev(wrapper).attributes('disabled')).toBeDefined()
    expect(next(wrapper).attributes('disabled')).toBeDefined()
    // Resolved → spinner clears.
    await wrapper.setProps({ loading: false })
    expect(wrapper.find('.animate-spin').exists()).toBe(false)
  })
})

// Over a URL-synced listing (the default `linked` mode, with a router) Prev/Next are real
// `<a href>` links — crawlable, openable in a new tab — while a plain left click still pages
// through the model exactly as the buttons did.
describe('CardPagination as links', () => {
  async function mountLinked(
    url: string,
    props: { page: number; total?: number; loading?: boolean; linked?: boolean },
  ) {
    const router = createRouter({
      history: createMemoryHistory(),
      routes: [{ path: '/:pathMatch(.*)*', component: { render: () => null } }],
    })
    await router.push(url)
    await router.isReady()
    const push = vi.spyOn(router, 'push')
    const replace = vi.spyOn(router, 'replace')
    const wrapper = mount(CardPagination, {
      props: {
        page: props.page,
        pageSize: 60,
        total: props.total ?? 300,
        ...(props.loading !== undefined ? { loading: props.loading } : {}),
        ...(props.linked !== undefined ? { linked: props.linked } : {}),
      },
      global: { plugins: [router] },
    })
    const links = () => wrapper.findAll('a')
    return { wrapper, router, push, replace, prev: () => links()[0]!, next: () => links()[1]! }
  }

  it('links to the current path with ?page set, keeping every other query param', async () => {
    const { prev, next } = await mountLinked(
      '/cards/mtg/sets/blb?q=goblin&sort=price%3Adesc&page=3',
      {
        page: 3,
      },
    )
    const prevUrl = new URL(prev().attributes('href')!, 'http://x')
    const nextUrl = new URL(next().attributes('href')!, 'http://x')
    expect(prevUrl.pathname).toBe('/cards/mtg/sets/blb')
    expect(Object.fromEntries(prevUrl.searchParams)).toEqual({
      q: 'goblin',
      sort: 'price:desc',
      page: '2',
    })
    expect(nextUrl.pathname).toBe('/cards/mtg/sets/blb')
    expect(Object.fromEntries(nextUrl.searchParams)).toEqual({
      q: 'goblin',
      sort: 'price:desc',
      page: '4',
    })
    expect(prev().attributes('rel')).toBe('prev')
    expect(next().attributes('rel')).toBe('next')
  })

  it('drops ?page for page 1, matching the listings’ URL sync', async () => {
    const { prev } = await mountLinked('/collection/mtg/all?q=elf&page=2', { page: 2 })
    expect(prev().attributes('href')).toBe('/collection/mtg/all?q=elf')
  })

  it('pages through the model on a plain click without navigating', async () => {
    const { wrapper, next, push, replace } = await mountLinked('/cards/mtg?page=2', { page: 2 })
    const event = new MouseEvent('click', { button: 0, bubbles: true, cancelable: true })
    next().element.dispatchEvent(event)
    expect(event.defaultPrevented).toBe(true)
    expect(wrapper.emitted('update:page')).toEqual([[3]])
    // The pager itself never navigates — the model's owner (the URL sync) does.
    expect(push).not.toHaveBeenCalled()
    expect(replace).not.toHaveBeenCalled()
  })

  it('leaves modified clicks to the browser', async () => {
    const { wrapper, next } = await mountLinked('/cards/mtg?page=2', { page: 2 })
    // Record whether the pager let the event through, then stop jsdom's own (unimplemented)
    // link navigation so the run stays quiet.
    const seen: boolean[] = []
    const record = (event: Event) => {
      seen.push(event.defaultPrevented)
      event.preventDefault()
    }
    wrapper.element.addEventListener('click', record)
    try {
      for (const init of [
        { ctrlKey: true },
        { metaKey: true },
        { shiftKey: true },
        { button: 1 },
      ]) {
        const event = new MouseEvent('click', {
          button: 0,
          ...init,
          bubbles: true,
          cancelable: true,
        })
        next().element.dispatchEvent(event)
      }
    } finally {
      wrapper.element.removeEventListener('click', record)
    }
    expect(seen).toEqual([false, false, false, false])
    expect(wrapper.emitted('update:page')).toBeUndefined()
  })

  it('scrolls its section into view on a plain click, as the buttons did (#258)', async () => {
    const router = createRouter({
      history: createMemoryHistory(),
      routes: [{ path: '/:pathMatch(.*)*', component: { render: () => null } }],
    })
    await router.push('/cards/mtg')
    const scrollIntoView = vi.fn<() => void>()
    const wrapper = mount(CardPagination, {
      props: {
        page: 1,
        pageSize: 60,
        total: 300,
        scrollTarget: { scrollIntoView } as unknown as HTMLElement,
      },
      global: { plugins: [router] },
    })
    await wrapper.findAll('a')[1]!.trigger('click')
    expect(wrapper.emitted('update:page')).toEqual([[2]])
    expect(scrollIntoView).toHaveBeenCalledTimes(1)
  })

  it('makes a disabled end an inert, non-followable link', async () => {
    const first = await mountLinked('/cards/mtg', { page: 1 })
    expect(first.prev().attributes('href')).toBeUndefined()
    expect(first.prev().attributes('rel')).toBeUndefined()
    expect(first.prev().attributes('aria-disabled')).toBe('true')
    expect(first.next().attributes('href')).toBe('/cards/mtg?page=2')
    expect(first.next().attributes('aria-disabled')).toBeUndefined()
    await first.prev().trigger('click')
    expect(first.wrapper.emitted('update:page')).toBeUndefined()

    const last = await mountLinked('/cards/mtg?page=5', { page: 5 })
    expect(last.next().attributes('href')).toBeUndefined()
    expect(last.next().attributes('aria-disabled')).toBe('true')
    expect(last.prev().attributes('href')).toBe('/cards/mtg?page=4')
  })

  it('disables both links while a page loads', async () => {
    const { wrapper, prev, next } = await mountLinked('/cards/mtg?page=3', {
      page: 3,
      loading: true,
    })
    expect(prev().attributes('href')).toBeUndefined()
    expect(next().attributes('href')).toBeUndefined()
    expect(prev().attributes('aria-disabled')).toBe('true')
    expect(next().attributes('aria-disabled')).toBe('true')
    expect(wrapper.findAll('.animate-spin')).toHaveLength(2)
    await next().trigger('click')
    expect(wrapper.emitted('update:page')).toBeUndefined()
    await wrapper.setProps({ loading: false })
    expect(next().attributes('href')).toBe('/cards/mtg?page=4')
  })

  it('stays buttons when the page is local state (linked=false)', async () => {
    const { wrapper } = await mountLinked('/sealed/mtg/200?q=elf', { page: 2, linked: false })
    expect(wrapper.find('a').exists()).toBe(false)
    expect(wrapper.findAll('button')).toHaveLength(2)
    await wrapper.findAll('button')[1]!.trigger('click')
    expect(wrapper.emitted('update:page')).toEqual([[3]])
  })
})

// The count row's small form: icon buttons with names, over the very same links.
describe('CardPagination compact', () => {
  it('keeps crawlable links, named for assistive tech', async () => {
    const router = createRouter({
      history: createMemoryHistory(),
      routes: [{ path: '/:pathMatch(.*)*', component: { render: () => null } }],
    })
    await router.push('/cards/mtg/cards?q=t:goblin&page=2')
    const wrapper = mount(CardPagination, {
      props: { page: 2, pageSize: 60, total: 300, compact: true },
      global: { plugins: [router] },
    })
    const prevLink = wrapper.get('a[rel="prev"]')
    const nextLink = wrapper.get('a[rel="next"]')
    expect(prevLink.attributes('href')).toBe('/cards/mtg/cards?q=t:goblin')
    expect(prevLink.attributes('aria-label')).toBe('Previous page')
    expect(nextLink.attributes('href')).toBe('/cards/mtg/cards?q=t:goblin&page=3')
    expect(nextLink.attributes('aria-label')).toBe('Next page')
    expect(wrapper.text()).toBe('Page 2 of 5')
  })

  it('still hides on a single page', () => {
    const wrapper = mount(CardPagination, {
      props: { page: 1, pageSize: 60, total: 10, compact: true },
    })
    expect(wrapper.text()).toBe('')
  })
})
