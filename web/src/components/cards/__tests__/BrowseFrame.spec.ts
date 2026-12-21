import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { mount } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'
import { createMemoryHistory, createRouter } from 'vue-router'
import BrowseFrame from '../BrowseFrame.vue'

/** Answer the frame's two width queries as a window `width` px wide would. */
function stubWidth(width: number) {
  vi.stubGlobal('matchMedia', (query: string) => {
    const rem = Number(/min-width: (\d+)rem/.exec(query)?.[1] ?? 0)
    return {
      matches: width >= rem * 16,
      addEventListener: () => {},
      removeEventListener: () => {},
    }
  })
}

async function mountFrame(props: Record<string, unknown> = {}, url = '/cards/mtg/cards') {
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [{ path: '/:pathMatch(.*)*', component: { render: () => null } }],
  })
  await router.push(url)
  return mount(BrowseFrame, {
    props: {
      search: '',
      page: 1,
      placeholder: 'Search',
      pageSize: 60,
      total: 130,
      hasResults: true,
      ...props,
    },
    slots: {
      actions: '<button class="sort">Sort</button>',
      count: '130 cards',
      controls: '<button class="ghosts">Ghosts</button>',
      default: '<div class="grid-slot" />',
    },
    // The tag controls read suggestions; nothing here is about them.
    global: { plugins: [router], stubs: { TagFilter: true } },
    attachTo: document.body,
  })
}

const filtersButton = '[aria-label^="Advanced search filters"]'

beforeEach(() => {
  localStorage.clear()
  setActivePinia(createPinia())
})
afterEach(() => {
  vi.unstubAllGlobals()
  document.body.innerHTML = ''
})

describe('BrowseFrame', () => {
  it('shows the filter column at xl, and marks the frame so the grid gives up a column', async () => {
    stubWidth(1440)
    const wrapper = await mountFrame()
    expect(wrapper.find('aside[aria-label="Filters"]').exists()).toBe(true)
    expect(wrapper.find('[data-filter-column] .grid-slot').exists()).toBe(true)
    expect(wrapper.get(filtersButton).attributes('aria-expanded')).toBe('true')
  })

  it('hides the column on the Filters button and remembers it', async () => {
    stubWidth(1440)
    const wrapper = await mountFrame()
    await wrapper.get(filtersButton).trigger('click')
    expect(wrapper.find('aside').exists()).toBe(false)
    expect(wrapper.find('[data-filter-column]').exists()).toBe(false)
    expect(wrapper.get(filtersButton).attributes('aria-expanded')).toBe('false')

    setActivePinia(createPinia())
    expect((await mountFrame()).find('aside').exists()).toBe(false)
  })

  it('uses the popover below xl, whatever the column preference says', async () => {
    stubWidth(1024)
    const wrapper = await mountFrame({ search: 'c:r t:goblin' })
    expect(wrapper.find('aside').exists()).toBe(false)
    expect(wrapper.get(filtersButton).text()).toContain('2')
    await wrapper.get(filtersButton).trigger('click')
    expect(document.body.querySelector('[data-slot="popover-content"]')?.textContent).toContain(
      'Rarity',
    )
  })

  it('writes a column filter into the search it shares with the box', async () => {
    stubWidth(1440)
    const wrapper = await mountFrame({ search: 'dragon' })
    await wrapper.get('aside [aria-label="Red"]').trigger('click')
    expect(wrapper.emitted('update:search')).toEqual([['dragon c:r']])
  })

  it('keeps the actions in the sticky bar, and under it on a phone', async () => {
    stubWidth(1440)
    expect((await mountFrame()).find('.sticky.top-safe-0 .sort').exists()).toBe(true)
    stubWidth(390)
    const phone = await mountFrame()
    expect(phone.find('.sticky.top-safe-0 .sort').exists()).toBe(false)
    expect(phone.findAll('.sort')).toHaveLength(1)
  })

  it('pages from the count row and the foot, both as links', async () => {
    const wrapper = await mountFrame({ page: 2 }, '/cards/mtg/cards?q=t:elf&page=2')
    const next = wrapper.findAll('a[rel="next"]').map((a) => a.attributes('href'))
    expect(next).toEqual(['/cards/mtg/cards?q=t:elf&page=3', '/cards/mtg/cards?q=t:elf&page=3'])
  })

  it('drops the pagers, not the controls, when there is nothing to page', async () => {
    const wrapper = await mountFrame({ hasResults: false })
    expect(wrapper.find('a[rel="next"]').exists()).toBe(false)
    expect(wrapper.find('.ghosts').exists()).toBe(true)
    expect(wrapper.find('.sort').exists()).toBe(true)
  })

  it('offers no card filters or syntax help over a plain-text search', async () => {
    stubWidth(1440)
    const wrapper = await mountFrame({ cardSyntax: false, searchLabel: 'Search sealed products' })
    expect(wrapper.find('aside').exists()).toBe(false)
    expect(wrapper.find(filtersButton).exists()).toBe(false)
    expect(wrapper.find('[aria-label="Search syntax help"]').exists()).toBe(false)
    expect(wrapper.find('input[aria-label="Search sealed products"]').exists()).toBe(true)
  })

  it('keeps the syntax guide one press away', async () => {
    const wrapper = await mountFrame()
    await wrapper.get('[aria-label="Search syntax help"]').trigger('click')
    expect(document.body.querySelector('a[href="https://scryfall.com/docs/syntax"]')).not.toBeNull()
  })
})
