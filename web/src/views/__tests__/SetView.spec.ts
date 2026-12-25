import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { flushPromises, mount } from '@vue/test-utils'
import { createPinia } from 'pinia'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { createMemoryHistory, createRouter } from 'vue-router'
import SetView from '../SetView.vue'

// The set page's stats panel: opened from the title row, and closed from there or from the
// panel's own header.

beforeEach(() => {
  // Nothing here depends on the data, so every read stays in flight.
  vi.stubGlobal(
    'fetch',
    vi.fn<typeof fetch>(() => new Promise(() => {})),
  )
})
afterEach(() => {
  vi.unstubAllGlobals()
  document.body.replaceChildren()
})

async function render() {
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [{ path: '/:p(.*)*', component: { template: '<div />' } }],
  })
  await router.push('/cards/mtg/sets/neo')
  const wrapper = mount(SetView, {
    props: { game: 'mtg', code: 'neo' },
    attachTo: document.body,
    global: {
      plugins: [router, createPinia(), [VueQueryPlugin, { queryClient: new QueryClient() }]],
      stubs: { BrowseFrame: true },
    },
  })
  await flushPromises()
  return wrapper
}

describe('SetView stats panel', () => {
  it('hands focus back to the opening button when closed from its own header', async () => {
    const wrapper = await render()
    const opener = wrapper.findAll('button').find((b) => b.text() === 'Set stats')!
    await opener.trigger('click')
    expect(opener.attributes('aria-expanded')).toBe('true')

    const header = wrapper.get<HTMLButtonElement>('section > button[aria-expanded="true"]')
    header.element.focus()
    await header.trigger('click')

    expect(wrapper.find('section > button[aria-expanded]').exists()).toBe(false)
    expect(opener.attributes('aria-expanded')).toBe('false')
    expect(document.activeElement).toBe(opener.element)
    wrapper.unmount()
  })
})
