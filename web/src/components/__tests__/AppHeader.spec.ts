import { describe, expect, it } from 'vitest'

import { flushPromises, mount } from '@vue/test-utils'
import { createPinia } from 'pinia'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { createMemoryHistory, createRouter } from 'vue-router'
import AppHeader from '../AppHeader.vue'

async function mountHeader(startAt: string) {
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [{ path: '/:rest(.*)*', component: { template: '<div />' } }],
  })
  router.push(startAt)
  await router.isReady()
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: Infinity } },
  })
  queryClient.setQueryData(['games'], { data: [{ id: 'mtg', name: 'Magic: The Gathering' }] })
  const wrapper = mount(AppHeader, {
    attachTo: document.body,
    global: { plugins: [createPinia(), router, [VueQueryPlugin, { queryClient }]] },
  })
  return { wrapper, router, queryClient }
}

describe('AppHeader', () => {
  it('leaves the search to the homepage there, and carries it everywhere else', async () => {
    const { wrapper, router } = await mountHeader('/')
    expect(wrapper.find('[role="search"]').exists()).toBe(false)
    await router.push('/cards/mtg')
    expect(wrapper.find('[role="search"] input[role="combobox"]').exists()).toBe(true)
    wrapper.unmount()
  })

  it('asks for nothing until a term is typed', async () => {
    const { wrapper, queryClient } = await mountHeader('/cards/mtg')
    await flushPromises()
    const fetching = queryClient
      .getQueryCache()
      .getAll()
      .filter((query) => ['search', 'decks'].includes(String(query.queryKey[0])))
      .map((query) => query.state.fetchStatus)
    expect(fetching.every((status) => status === 'idle')).toBe(true)
    wrapper.unmount()
  })

  it('unfolds the phone search row, focuses it, and folds it on navigation', async () => {
    const { wrapper, router } = await mountHeader('/cards/mtg')
    const row = wrapper.get('[role="search"]')
    const toggle = wrapper.get('button[aria-controls="site-search"]')
    expect(row.classes()).toEqual(expect.arrayContaining(['hidden', 'md:block']))
    expect(toggle.attributes('aria-expanded')).toBe('false')

    await toggle.trigger('click')
    await flushPromises()
    expect(row.classes()).not.toContain('hidden')
    expect(toggle.attributes('aria-expanded')).toBe('true')
    expect(document.activeElement).toBe(row.get('input').element)

    await router.push('/decks/mtg')
    expect(row.classes()).toContain('hidden')
    wrapper.unmount()
  })
})
