import { describe, expect, it } from 'vitest'
import { mount } from '@vue/test-utils'
import { createMemoryHistory, createRouter } from 'vue-router'
import ReleaseWindowStepper from '../ReleaseWindowStepper.vue'

// Older / Newer are real links to the window's `?month=` URL (crawlable, new-tab-able) while a
// plain click still emits `go`; a bound end stays a disabled button with no href.
async function mountStepper(url: string, props: { older: string | null; newer: string | null }) {
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [{ path: '/:pathMatch(.*)*', component: { render: () => null } }],
  })
  await router.push(url)
  return mount(ReleaseWindowStepper, { props, global: { plugins: [router] } })
}

describe('ReleaseWindowStepper', () => {
  it('links each enabled step to its window, keeping the other query params', async () => {
    const wrapper = await mountStepper('/releases/mtg?type=expansion&month=2024-06', {
      older: '2023-12',
      newer: null,
    })
    const older = wrapper.get('[data-test="release-older"]')
    expect(older.element.tagName).toBe('A')
    const url = new URL(older.attributes('href')!, 'http://x')
    expect(url.pathname).toBe('/releases/mtg')
    expect(Object.fromEntries(url.searchParams)).toEqual({ type: 'expansion', month: '2023-12' })

    const newer = wrapper.get('[data-test="release-newer"]')
    expect(newer.element.tagName).toBe('BUTTON')
    expect(newer.attributes('href')).toBeUndefined()
    expect(newer.attributes('disabled')).toBeDefined()
  })

  it('emits go on a plain click and leaves modified clicks to the browser', async () => {
    const wrapper = await mountStepper('/releases/mtg', { older: '2023-12', newer: null })
    const older = wrapper.get('[data-test="release-older"]').element
    const plain = new MouseEvent('click', { button: 0, bubbles: true, cancelable: true })
    older.dispatchEvent(plain)
    expect(plain.defaultPrevented).toBe(true)
    expect(wrapper.emitted('go')).toEqual([['2023-12']])

    const seen: boolean[] = []
    wrapper.element.addEventListener('click', (event: Event) => {
      seen.push(event.defaultPrevented)
      event.preventDefault() // keep jsdom from attempting the navigation
    })
    older.dispatchEvent(new MouseEvent('click', { ctrlKey: true, bubbles: true, cancelable: true }))
    expect(seen).toEqual([false])
    expect(wrapper.emitted('go')).toHaveLength(1)
  })
})
