import { beforeAll, describe, expect, it, vi } from 'vitest'

import { flushPromises, mount } from '@vue/test-utils'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { createMemoryHistory, createRouter } from 'vue-router'
import type { Component } from 'vue'
import type { Game } from '@/lib/api'
import AppTabBar from '../AppTabBar.vue'
import LibraryTabs from '../LibraryTabs.vue'

beforeAll(() => {
  // reka's Sheet leans on ResizeObserver, which jsdom doesn't implement.
  vi.stubGlobal(
    'ResizeObserver',
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    },
  )
})

const MTG: Game = {
  id: 'mtg',
  name: 'Magic: The Gathering',
  publisher: 'Wizards',
  data_source: 'scryfall',
}

async function mountAt(component: Component, startAt = '/', games: Game[] = [MTG]) {
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [{ path: '/:rest(.*)*', component: { template: '<div />' } }],
  })
  router.push(startAt)
  await router.isReady()
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  queryClient.setQueryData(['games'], { data: games })
  return mount(component, {
    attachTo: document.body,
    global: { plugins: [router, [VueQueryPlugin, { queryClient }]] },
  })
}

type Wrapper = Awaited<ReturnType<typeof mountAt>>
const links = (wrapper: Wrapper) =>
  wrapper.findAll('a').map((a) => [a.text(), a.attributes('href')])
const lit = (wrapper: Wrapper) =>
  wrapper.findAll('a[aria-current]').map((a) => [a.text(), a.attributes('aria-current')])

describe('AppTabBar', () => {
  it('links Home, Browse, Scan and Library, then a More button', async () => {
    const wrapper = await mountAt(AppTabBar)
    expect(links(wrapper)).toEqual([
      ['Home', '/'],
      ['Browse', '/cards/mtg'],
      ['Scan', '/scan'],
      ['Library', '/collection/mtg'],
    ])
    expect(wrapper.get('button').text()).toBe('More')
    wrapper.unmount()
  })

  it('falls back to the all-games landings while no game is known', async () => {
    const wrapper = await mountAt(AppTabBar, '/', [])
    expect(links(wrapper).map(([, href]) => href)).toEqual(['/', '/cards', '/scan', '/collection'])
    wrapper.unmount()
  })

  it.each([
    ['/', [['Home', 'page']]],
    ['/cards/mtg', [['Browse', 'page']]],
    ['/trends/mtg', [['Browse', 'true']]],
    ['/decks/mtg/precons/x', [['Browse', 'true']]],
    ['/decks/mtg/12', [['Library', 'true']]],
    // Scan sits in the library group but has a tab of its own.
    ['/scan', [['Scan', 'page']]],
    ['/tools/mtg/life', []],
    ['/profile', []],
  ])('on %s lights %j', async (path, expected) => {
    const wrapper = await mountAt(AppTabBar, path)
    expect(lit(wrapper)).toEqual(expected)
    wrapper.unmount()
  })

  it('opens the full navigation drawer from More', async () => {
    const wrapper = await mountAt(AppTabBar)
    await wrapper.get('button').trigger('click')
    await flushPromises()
    expect(document.querySelector('[role="dialog"] a[href="/tools/mtg/life"]')).toBeTruthy()
    wrapper.unmount()
  })
})

describe('LibraryTabs', () => {
  it('links the four library landings and marks the current one', async () => {
    const wrapper = await mountAt(LibraryTabs, '/binders/mtg')
    expect(links(wrapper)).toEqual([
      ['Collection', '/collection/mtg'],
      ['Decks', '/decks/mtg'],
      ['Binders', '/binders/mtg'],
      ['Wish list', '/wishlist/mtg'],
    ])
    expect(lit(wrapper)).toEqual([['Binders', 'page']])
    expect(wrapper.get('nav').classes()).toContain('md:hidden')
    wrapper.unmount()
  })

  it('renders nothing off the landings', async () => {
    for (const path of ['/', '/binders/mtg/4', '/scan', '/cards/mtg']) {
      const wrapper = await mountAt(LibraryTabs, path)
      expect(wrapper.find('nav').exists()).toBe(false)
      wrapper.unmount()
    }
  })
})
