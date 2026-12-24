import { afterEach, describe, expect, it, vi } from 'vitest'
import { defineComponent, h } from 'vue'
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils'
import { createPinia } from 'pinia'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { createMemoryHistory, createRouter } from 'vue-router'
import CardDetailContent from '../CardDetailContent.vue'
import { makeCard } from '@/test/fixtures'
import type { Card } from '@/lib/api'

// The card detail body's structure: which section sits in which zone, once each, in an order
// that reads sensibly on a phone. The sections' own behaviour has its own specs, so the ones
// that fetch are stand-ins named after themselves.
vi.mock('@/lib/api', async (original) => ({
  ...(await original<typeof import('@/lib/api')>()),
  getCard: vi.fn<() => Promise<never>>(() => Promise.reject(new Error('offline'))),
}))

const SECTIONS = [
  'PriceChart',
  'CardPrints',
  'CardBuyLinks',
  'CollectionControls',
  'SetPriceAlertButton',
  'PrintCardButton',
  'SendToDisplayButton',
  'CardBinderRefs',
  'CardTags',
  'CardRulings',
  'CardCombos',
  'CardDecks',
  'CardSealedProducts',
  'CardReferenceLinks',
]
const stubs = Object.fromEntries(
  SECTIONS.map((name) => [
    name,
    defineComponent({ name, inheritAttrs: false, render: () => h('i', { 'data-section': name }) }),
  ]),
)

let wrapper: VueWrapper
afterEach(() => wrapper?.unmount())

async function mountContent(card: Card | null) {
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [{ path: '/:rest(.*)*', component: { template: '<div />' } }],
  })
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: Infinity } },
  })
  if (card) queryClient.setQueryData(['card', 'mtg', 'c1'], card)
  wrapper = mount(CardDetailContent, {
    props: { game: 'mtg', id: 'c1' },
    global: { plugins: [router, createPinia(), [VueQueryPlugin, { queryClient }]], stubs },
  })
  return wrapper
}

const sectionsIn = (zone: string) =>
  wrapper
    .get(`[data-zone="${zone}"]`)
    .findAll('[data-section]')
    .map((el) => el.attributes('data-section'))

describe('CardDetailContent', () => {
  it('puts every section in its zone, exactly once', async () => {
    await mountContent(makeCard('c1', { oracle_text: 'Draw a card.', legalities: {} }))

    expect(sectionsIn('own')).toEqual([
      'CollectionControls',
      'CollectionControls', // the wish-list twin
      'SetPriceAlertButton',
      'PrintCardButton',
      'SendToDisplayButton',
      'CardBinderRefs',
    ])
    expect(sectionsIn('core')).toEqual(['CardTags', 'CardTags'])
    expect(sectionsIn('market')).toEqual(['PriceChart', 'CardPrints', 'CardBuyLinks'])
    expect(sectionsIn('more')).toEqual([
      'CardRulings',
      'CardCombos',
      'CardDecks',
      'CardSealedProducts',
      'CardReferenceLinks',
    ])
    expect(wrapper.get('[data-zone="core"]').text()).toContain('Draw a card.')
    expect(wrapper.get('[data-zone="core"]').text()).toContain('Format legality')
    expect(wrapper.get('[data-zone="market"]').text()).toContain('$0.25')
    expect(wrapper.findAll('h1')).toHaveLength(1)
    expect(wrapper.findAll('h2').filter((el) => el.text() === 'Prices')).toHaveLength(1)
  })

  it('keeps focusable controls out of the price cell, which moves up on a phone', async () => {
    await mountContent(makeCard('c1'))
    const prices = wrapper.findAll('h2').find((el) => el.text() === 'Prices')!
    expect(prices.element.parentElement!.querySelector('a, button, input')).toBeNull()
  })

  it('leaves the price cell empty for a card with no price', async () => {
    await mountContent(
      makeCard('c1', {
        prices: { usd: null, usd_foil: null, usd_etched: null, eur: null, tix: null },
      }),
    )
    expect(wrapper.text()).not.toContain('Prices')
    expect(sectionsIn('market')).toContain('PriceChart')
  })

  it('shows one image per separately printed face, and each face’s rules', async () => {
    const face = (name: string, oracle_text: string) => ({
      name,
      oracle_text,
      mana_cost: null,
      type_line: null,
      power: null,
      toughness: null,
      loyalty: null,
      has_image: true,
    })
    await mountContent(
      makeCard('c1', {
        layout: 'transform',
        has_image: true,
        faces: [face('Day', 'Howl.'), face('Night', 'Bite.')] as unknown as Card['faces'],
      }),
    )
    const labels = wrapper
      .get('[data-zone="own"]')
      .findAll('button')
      .map((el) => el.attributes('aria-label'))
    expect(labels).toEqual(['Enlarge image of Day', 'Enlarge image of Night'])
    expect(wrapper.get('[data-zone="core"]').text()).toContain('Bite.')
  })

  it('mounts the route-keyed sections while the card itself is still loading', async () => {
    await mountContent(null)
    expect(sectionsIn('market')).toEqual(['PriceChart', 'CardPrints'])
    expect(sectionsIn('own')).toEqual([])
  })

  it('says so when the card cannot be found', async () => {
    await mountContent(null)
    await flushPromises()
    expect(wrapper.text()).toBe('Card not found.')
  })
})
