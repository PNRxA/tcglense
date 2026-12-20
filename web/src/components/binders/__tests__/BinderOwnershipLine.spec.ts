import { describe, expect, it } from 'vitest'
import { mount } from '@vue/test-utils'
import { createMemoryHistory, createRouter } from 'vue-router'
import type { BinderOwnershipSummary } from '@/lib/binderOwnership'
import BinderOwnershipLine from '../BinderOwnershipLine.vue'

// The signed-in visitor's line under a public binder: how many of its cards they own and, on a
// multi-page binder, a `?page=` link per page holding one (other query params kept) — else a
// quiet "none" line, or nothing for an empty binder.

async function render(
  summary: BinderOwnershipSummary,
  multiPage: boolean,
  at = '/binder',
  coverSlots = 0,
) {
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [{ path: '/:p(.*)*', component: { template: '<div />' } }],
  })
  await router.push(at)
  await router.isReady()
  const wrapper = mount(BinderOwnershipLine, {
    props: { summary, multiPage, coverSlots },
    global: { plugins: [router] },
  })
  return wrapper
}

const text = (wrapper: { text: () => string }) => wrapper.text().replace(/\s+/g, ' ').trim()

describe('BinderOwnershipLine', () => {
  it('a single-page binder: the count with a closing period and no page links', async () => {
    const wrapper = await render({ matched: 3, total: 10, pages: [0] }, false)
    expect(text(wrapper)).toBe('You own 3 of the 10 cards in this binder.')
    expect(wrapper.findAll('a')).toHaveLength(0)
  })

  it('matches on one page of several: the singular "on page" and one link', async () => {
    const wrapper = await render({ matched: 2, total: 12, pages: [1] }, true)
    // The flex row's gap spaces the sentence from its links, so read them apart.
    expect(text(wrapper.get('span'))).toBe('You own 2 of the 12 cards in this binder — on page')
    const links = wrapper.findAll('a')
    expect(links).toHaveLength(1)
    expect(links[0]!.text()).toBe('2')
    expect(links[0]!.attributes('aria-label')).toBe('Turn to page 2')
  })

  it('page 1 drops the page param, later pages set it, other params are kept', async () => {
    const wrapper = await render(
      { matched: 4, total: 12, pages: [0, 2] },
      true,
      '/binder?sort=name&page=2',
    )
    expect(text(wrapper.get('span'))).toMatch(/— on pages$/)
    const links = wrapper.findAll('a')
    expect(links.map((a) => a.text())).toEqual(['1', '3'])
    const [first, third] = links
    expect(first!.attributes('href')).toBe('/binder?sort=name')
    expect(third!.attributes('href')).toBe('/binder?sort=name&page=3')
  })

  it('none held: the quiet line', async () => {
    const wrapper = await render({ matched: 0, total: 5, pages: [] }, true)
    expect(text(wrapper)).toBe('None of these cards are in your collection.')
    expect(wrapper.find('[data-testid="binder-ownership"]').exists()).toBe(false)
  })

  it('an empty binder renders nothing', async () => {
    const wrapper = await render({ matched: 0, total: 0, pages: [] }, false)
    expect(wrapper.find('p').exists()).toBe(false)
    expect(text(wrapper)).toBe('')
  })

  it('a one-card binder says "card"', async () => {
    const wrapper = await render({ matched: 1, total: 1, pages: [0] }, false)
    expect(text(wrapper)).toBe('You own 1 of the 1 card in this binder.')
  })

  it('names the cover, and links page 1 explicitly on a binder that opens on it', async () => {
    const wrapper = await render({ matched: 3, total: 9, pages: [-1, 0, 2] }, true, '/binder', 2)
    // The flex row's gap spaces the pieces, so compare them unspaced.
    expect(wrapper.text().replace(/\s+/g, '')).toBe(
      'Youown3ofthe9cardsinthisbinder—onthecover,pages1,3',
    )
    const links = wrapper.findAll('a')
    expect(links.map((a) => a.attributes('href'))).toEqual([
      '/binder',
      '/binder?page=1',
      '/binder?page=3',
    ])
    expect(links[0]!.attributes('aria-label')).toBe('Turn to the cover')
  })
})
