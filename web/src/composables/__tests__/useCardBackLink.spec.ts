import { describe, it, expect } from 'vitest'
import { computed, defineComponent, h, inject, nextTick, ref, type Ref } from 'vue'
import { mount } from '@vue/test-utils'
import { createRouter, createWebHistory, useRoute, type Router } from 'vue-router'
import type { Card } from '@/lib/api'
import { trackPageReferrer } from '@/router/pageReferrer'
import { useCardBackLink } from '../useCardBackLink'

// A minimal card in Bloomburrow (`blb`), enough for the back-link's set fallback/label.
function makeCard(): Card {
  return {
    id: 'dummy-blb-0001',
    name: 'Dummy Card',
    set_code: 'blb',
    set_name: 'Bloomburrow',
    collector_number: '1',
    rarity: 'rare',
    lang: 'en',
    released_at: '2024-08-02',
    mana_cost: '{1}',
    cmc: 1,
    type_line: 'Creature',
    oracle_text: null,
    power: null,
    toughness: null,
    loyalty: null,
    color_identity: [],
    colors: [],
    layout: 'normal',
    prices: { usd: '1.00', usd_foil: null, usd_etched: null, eur: null, tix: null },
    has_image: false,
    drop_name: null,
    drop_slug: null,
    drop_noun: null,
    secret_lair_bonus: false,
    secret_lair_spend_incentive: false,
    faces: [],
    legalities: null,
  }
}

// The real named routes the back-link resolves against (a card can be opened from any
// list section — catalog, collection, wish list). Each renders a placeholder except the
// card route, which hosts the composable.
const routes = [
  { path: '/', name: 'home', component: { template: '<div />' } },
  { path: '/cards/:game', name: 'game', component: { template: '<div />' } },
  { path: '/cards/:game/cards', name: 'game-cards', component: { template: '<div />' } },
  { path: '/cards/:game/sets/:code', name: 'set', component: { template: '<div />' } },
  { path: '/collection/:game', name: 'game-collection', component: { template: '<div />' } },
  {
    path: '/collection/:game/cards',
    name: 'game-collection-cards',
    component: { template: '<div />' },
  },
  {
    path: '/collection/:game/sets/:code',
    name: 'game-collection-set',
    component: { template: '<div />' },
  },
  { path: '/wishlist/:game', name: 'game-wishlist', component: { template: '<div />' } },
  { path: '/wishlist/:game/cards', name: 'wishlist-cards', component: { template: '<div />' } },
  { path: '/wishlist/:game/sets/:code', name: 'wishlist-set', component: { template: '<div />' } },
  { path: '/sealed/:game/:id', name: 'sealed-product', component: { template: '<div />' } },
  { path: '/decks/:game/precons/:slug', name: 'precon', component: { template: '<div />' } },
  { path: '/docs', name: 'docs', component: { template: '<div />' } },
  { path: '/cards/:game/cards/:id', name: 'card', component: Host() },
]

// Card-route component: calls the composable and renders the resolved link so the test
// can read its `to`/label. The card object is injected so we don't need route props.
function Host() {
  return defineComponent({
    setup() {
      const route = useRoute()
      const game = computed(() => String(route.params.game))
      const card = inject<Ref<Card | undefined>>('card')!
      const link = useCardBackLink(game, card)
      return () => h('a', { href: link.value.to }, link.value.label)
    },
  })
}

// Start a fresh "tab" (jsdom's window.history is shared across tests, so its current entry is
// wiped first), install the page-referrer tracker the app installs at router creation, navigate
// through `from` (the referrer, if any) to the card page, and mount the tree. Without `from` the
// card page is a direct load — no previous page.
async function mountCardPage(from?: string, card: Card | undefined = makeCard()) {
  window.history.replaceState(null, '', '/')
  const router = createRouter({ history: createWebHistory(), routes })
  trackPageReferrer(router)
  if (from) await router.push(from)
  await router.push('/cards/mtg/cards/dummy-blb-0001')
  await router.isReady()
  const wrapper = mount(
    { template: '<router-view />' },
    { global: { plugins: [router], provide: { card: ref(card) } } },
  )
  await nextTick()
  const read = () => {
    const a = wrapper.find('a')
    return { to: a.attributes('href'), label: a.text() }
  }
  return { router, read, wrapper }
}

async function backLink(from?: string, card: Card | undefined = makeCard()) {
  const { router, read, wrapper } = await mountCardPage(from, card)
  const link = read()
  wrapper.unmount()
  router.options.history.destroy()
  return link
}

async function navigate(router: Router, to: Parameters<Router['push']>[0]) {
  await router.push(to)
  await nextTick()
}

describe('useCardBackLink', () => {
  it('falls back to the card set on a direct load (no referrer)', async () => {
    expect(await backLink()).toEqual({ to: '/cards/mtg/sets/blb', label: 'Bloomburrow' })
  })

  it('points at the catalog set the card was opened from', async () => {
    expect(await backLink('/cards/mtg/sets/blb?card=dummy-blb-0001')).toEqual({
      to: '/cards/mtg/sets/blb',
      label: 'Bloomburrow',
    })
  })

  it('points at the catalog all-cards list, preserving its search', async () => {
    expect(await backLink('/cards/mtg/cards?q=bolt&card=dummy-blb-0001')).toEqual({
      to: '/cards/mtg/cards?q=bolt',
      label: 'All cards',
    })
  })

  it('returns to a collection set the card was opened from', async () => {
    expect(await backLink('/collection/mtg/sets/blb?card=dummy-blb-0001')).toEqual({
      to: '/collection/mtg/sets/blb',
      label: 'Bloomburrow',
    })
  })

  it('returns to the all-owned collection list', async () => {
    expect(await backLink('/collection/mtg/cards?card=dummy-blb-0001')).toEqual({
      to: '/collection/mtg/cards',
      label: 'Collection',
    })
  })

  it('returns to a wish-list set the card was opened from', async () => {
    expect(await backLink('/wishlist/mtg/sets/blb?card=dummy-blb-0001')).toEqual({
      to: '/wishlist/mtg/sets/blb',
      label: 'Bloomburrow',
    })
  })

  it('returns to the wish-list all-cards list', async () => {
    expect(await backLink('/wishlist/mtg/cards?card=dummy-blb-0001')).toEqual({
      to: '/wishlist/mtg/cards',
      label: 'Wish list',
    })
  })

  it('returns to the sealed product the card was opened from (Cards in this product)', async () => {
    expect(await backLink('/sealed/mtg/900003?card=dummy-blb-0001')).toEqual({
      to: '/sealed/mtg/900003',
      label: 'Sealed product',
    })
  })

  // Changed with the "back goes to the last page" rework: a referrer for another game used to be
  // ignored (falling through to the card's set); any previous in-app page now counts.
  it('returns to a previous page for a different game', async () => {
    expect(await backLink('/collection/other/cards?card=dummy-blb-0001')).toEqual({
      to: '/collection/other/cards',
      label: 'Collection',
    })
  })

  it('labels a set-scoped list for a different set generically', async () => {
    expect(await backLink('/cards/mtg/sets/otj?card=dummy-blb-0001')).toEqual({
      to: '/cards/mtg/sets/otj',
      label: 'Set',
    })
  })

  // Previously an unlisted route fell through to the card's set page.
  it('returns to any previous page, with a generic label when the route is unnamed in the table', async () => {
    expect(await backLink('/docs')).toEqual({ to: '/docs', label: 'Back' })
  })

  // The reported bug: page → open a modal → close it → the back link re-opened the modal (on the
  // product page) or lost the real origin (here, degrading to the set page). It must keep pointing
  // at the previous page with no modal state.
  it('ignores opening and closing a modal on the card page', async () => {
    const { router, read } = await mountCardPage('/cards/mtg/cards?q=bolt&card=dummy-blb-0001')
    await navigate(router, { query: { card: 'dummy-blb-0002' } })
    expect(read()).toEqual({ to: '/cards/mtg/cards?q=bolt', label: 'All cards' })
    await navigate(router, { query: {} })
    expect(read()).toEqual({ to: '/cards/mtg/cards?q=bolt', label: 'All cards' })
    router.options.history.destroy()
  })

  it('points at the previous card after a card → card hop (issue #63)', async () => {
    const { router, read } = await mountCardPage('/cards/mtg/sets/blb')
    await navigate(router, '/cards/mtg/cards/dummy-blb-0002')
    expect(read()).toEqual({ to: '/cards/mtg/cards/dummy-blb-0001', label: 'Card' })
    router.options.history.destroy()
  })

  // A precon page's card tiles open the modal over the precon route, so this only bites when a
  // card's full page is reached directly from one — a new tab, or the tile's anchor followed
  // rather than clicked. It used to fall through to the card's set page.
  it('returns to the preconstructed deck it was opened from', async () => {
    expect(await backLink('/decks/mtg/precons/avengers-assemble-msc')).toEqual({
      to: '/decks/mtg/precons/avengers-assemble-msc',
      label: 'Preconstructed deck',
    })
  })
})
