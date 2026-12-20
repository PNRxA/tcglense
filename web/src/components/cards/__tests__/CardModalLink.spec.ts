import { describe, expect, it } from 'vitest'
import { defineComponent } from 'vue'
import { mount } from '@vue/test-utils'
import { createMemoryHistory, createRouter } from 'vue-router'
import CardModalLink from '../CardModalLink.vue'

// The shared "open this card in the modal" link: the href stays the real card page, a plain
// left-click adds `?card=` over the current route instead of navigating, and anything else
// (a modifier click asking for a new tab) is left to the browser.
const Page = defineComponent({ template: '<div />' })

async function render(at: string, attrs: Record<string, unknown> = {}) {
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [
      { path: '/stats/:game/records', component: Page },
      { path: '/u/:handle/binders/:id', component: Page },
      { path: '/cards/:game/cards/:id', component: Page },
    ],
  })
  await router.push(at)
  await router.isReady()
  const wrapper = mount(CardModalLink, {
    props: { game: 'mtg', id: 'sol' },
    attrs,
    slots: { default: 'Sol Ring' },
    global: { plugins: [router] },
  })
  return { wrapper, router }
}

describe('CardModalLink', () => {
  it('keeps the card page as the href and passes attributes through to the anchor', async () => {
    const { wrapper } = await render('/stats/mtg/records', {
      class: 'truncate',
      title: 'Sol Ring',
      'aria-hidden': 'true',
      tabindex: '-1',
    })
    const a = wrapper.get('a')
    expect(a.attributes('href')).toBe('/cards/mtg/cards/sol')
    expect(a.text()).toBe('Sol Ring')
    expect(a.classes()).toContain('truncate')
    expect(a.attributes('title')).toBe('Sol Ring')
    expect(a.attributes('aria-hidden')).toBe('true')
    expect(a.attributes('tabindex')).toBe('-1')
  })

  it('a plain left-click opens the modal over the current page, keeping its query', async () => {
    const { wrapper, router } = await render('/stats/mtg/records?page=2')
    await wrapper.get('a').trigger('click', { button: 0 })
    await new Promise((r) => setTimeout(r))
    expect(router.currentRoute.value.path).toBe('/stats/mtg/records')
    expect(router.currentRoute.value.query).toMatchObject({ page: '2', card: 'sol' })
    // A route with a `:game` param feeds the dialog its game from the path.
    expect(router.currentRoute.value.query.game).toBeUndefined()
  })

  it('carries the game in the query on a route without a `:game` param', async () => {
    const { wrapper, router } = await render('/u/alice-0001/binders/5')
    await wrapper.get('a').trigger('click', { button: 0 })
    await new Promise((r) => setTimeout(r))
    expect(router.currentRoute.value.path).toBe('/u/alice-0001/binders/5')
    expect(router.currentRoute.value.query).toMatchObject({ card: 'sol', game: 'mtg' })
  })

  it('leaves a modifier click to the browser', async () => {
    const { wrapper, router } = await render('/stats/mtg/records')
    const anchor = wrapper.get('a').element
    // Runs after the component's own handler: record whether it took the click over, then stop
    // jsdom from attempting the (unimplemented) navigation the browser would perform.
    let takenOver: boolean | null = null
    anchor.addEventListener('click', (e) => {
      takenOver = e.defaultPrevented
      e.preventDefault()
    })
    anchor.dispatchEvent(
      new MouseEvent('click', { ctrlKey: true, bubbles: true, cancelable: true }),
    )
    await new Promise((r) => setTimeout(r))
    expect(takenOver).toBe(false)
    expect(router.currentRoute.value.query.card).toBeUndefined()
  })
})
