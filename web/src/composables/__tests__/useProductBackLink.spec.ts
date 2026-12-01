import { describe, it, expect } from 'vitest'
import { computed, defineComponent, h, nextTick } from 'vue'
import { mount } from '@vue/test-utils'
import { createRouter, createWebHistory, useRoute } from 'vue-router'
import { trackPageReferrer } from '@/router/pageReferrer'
import { useProductBackLink } from '../useProductBackLink'

// The real named routes a sealed product can be opened from: the sealed catalog surfaces (the
// per-game set-tile landing, the flat all-products browse, or a set-scoped browse — a product
// tile on either), the wish list's sealed section, and a card's "Sealed products" section — the
// card's full page, or the browse-grid card modal (`?card=<id>`) that can sit over any list
// route. Each renders a placeholder except the product route, which hosts the composable. The
// `products`/`sets` static-lead routes are declared alongside the bare `:id` product route so
// this also pins vue-router's specificity ranking — a `products` slug resolves to
// `game-sealed-products`, never as a product id.
const routes = [
  { path: '/', name: 'home', component: { template: '<div />' } },
  { path: '/cards/:game', name: 'game', component: { template: '<div />' } },
  { path: '/cards/:game/cards', name: 'game-cards', component: { template: '<div />' } },
  { path: '/cards/:game/sets/:code', name: 'set', component: { template: '<div />' } },
  { path: '/cards/:game/cards/:id', name: 'card', component: { template: '<div />' } },
  { path: '/sealed', name: 'sealed', component: { template: '<div />' } },
  { path: '/sealed/:game', name: 'game-sealed', component: { template: '<div />' } },
  {
    path: '/sealed/:game/products',
    name: 'game-sealed-products',
    component: { template: '<div />' },
  },
  { path: '/sealed/:game/sets/:code', name: 'game-sealed-set', component: { template: '<div />' } },
  { path: '/sealed/:game/:id', name: 'sealed-product', component: Host() },
  { path: '/wishlist/:game', name: 'game-wishlist', component: { template: '<div />' } },
  { path: '/collection/:game', name: 'game-collection', component: { template: '<div />' } },
  {
    path: '/decks/:game/precons/:slug',
    name: 'precon',
    component: { template: '<div />' },
  },
]

// Product-route component: calls the composable with the route's `:game` and renders the
// resolved link so the test can read its `to`/label.
function Host() {
  return defineComponent({
    setup() {
      const route = useRoute()
      const game = computed(() => String(route.params.game))
      const link = useProductBackLink(game)
      return () => h('a', { href: link.value.to }, link.value.label)
    },
  })
}

// Start a fresh "tab" (jsdom's window.history is shared across tests, so its current entry is
// wiped first), install the page-referrer tracker the app installs at router creation, navigate
// through `from` (the referrer, if any) to the product page, and mount the tree. Without `from`
// the product page is a direct load — no previous page.
async function mountProductPage(from?: string) {
  window.history.replaceState(null, '', '/')
  const router = createRouter({ history: createWebHistory(), routes })
  trackPageReferrer(router)
  if (from) await router.push(from)
  await router.push('/sealed/mtg/dummy-product')
  await router.isReady()
  const wrapper = mount({ template: '<router-view />' }, { global: { plugins: [router] } })
  await nextTick()
  const read = () => {
    const a = wrapper.find('a')
    return { to: a.attributes('href'), label: a.text() }
  }
  return { router, read, wrapper }
}

async function backLink(from?: string) {
  const { router, read, wrapper } = await mountProductPage(from)
  const link = read()
  wrapper.unmount()
  router.options.history.destroy()
  return link
}

describe('useProductBackLink', () => {
  it('falls back to the sealed browse on a direct load (no previous page)', async () => {
    expect(await backLink()).toEqual({ to: '/sealed/mtg', label: 'Sealed products' })
  })

  it('returns to the sealed browse it was opened from', async () => {
    expect(await backLink('/sealed/mtg')).toEqual({ to: '/sealed/mtg', label: 'Sealed products' })
  })

  it("preserves the sealed landing's filter state", async () => {
    expect(await backLink('/sealed/mtg?q=box')).toEqual({
      to: '/sealed/mtg?q=box',
      label: 'Sealed products',
    })
  })

  it('returns to the flat all-products browse it was opened from', async () => {
    expect(await backLink('/sealed/mtg/products?page=2')).toEqual({
      to: '/sealed/mtg/products?page=2',
      label: 'Sealed products',
    })
  })

  it('returns to the set-scoped browse it was opened from', async () => {
    expect(await backLink('/sealed/mtg/sets/blb?type=booster_box')).toEqual({
      to: '/sealed/mtg/sets/blb?type=booster_box',
      label: 'Sealed products',
    })
  })

  it('returns to the wish list it was opened from, preserving its sealed-product page', async () => {
    expect(await backLink('/wishlist/mtg?page=2')).toEqual({
      to: '/wishlist/mtg?page=2',
      label: 'Wish list',
    })
  })

  it('returns to the collection it was opened from', async () => {
    expect(await backLink('/collection/mtg')).toEqual({
      to: '/collection/mtg',
      label: 'Collection',
    })
  })

  // A precon page's "Buy sealed" link opens the product it ships in. Back must return to the
  // decklist being read, not dump the visitor on the sealed browse.
  it('returns to the preconstructed deck it was opened from', async () => {
    expect(await backLink('/decks/mtg/precons/avengers-assemble-msc')).toEqual({
      to: '/decks/mtg/precons/avengers-assemble-msc',
      label: 'Preconstructed deck',
    })
  })

  it('returns to another sealed product it was opened from (a linked sub-product)', async () => {
    expect(await backLink('/sealed/mtg/parent-product')).toEqual({
      to: '/sealed/mtg/parent-product',
      label: 'Sealed product',
    })
  })

  it("returns to the card's full detail page it was opened from", async () => {
    expect(await backLink('/cards/mtg/cards/dummy-card')).toEqual({
      to: '/cards/mtg/cards/dummy-card',
      label: 'Card',
    })
  })

  // Changed with the "back goes to the last page" rework: these two used to keep `?card=` and
  // re-open the card modal over the list. The back link never opens a modal now — it returns to
  // the clean list the modal sat on, list state (search) intact.
  it('returns to the clean set list a card modal sat on (no `?card`)', async () => {
    expect(await backLink('/cards/mtg/sets/blb?card=dummy-card')).toEqual({
      to: '/cards/mtg/sets/blb',
      label: 'Set',
    })
  })

  it("returns to the clean all-cards list a card modal sat on, preserving that list's search", async () => {
    expect(await backLink('/cards/mtg/cards?q=bolt&card=dummy-card&openedFrom=card:x')).toEqual({
      to: '/cards/mtg/cards?q=bolt',
      label: 'All cards',
    })
  })

  // Previously an unlisted route (here the homepage) fell through to the sealed browse.
  it('returns to any previous page', async () => {
    expect(await backLink('/')).toEqual({ to: '/', label: 'Home' })
  })

  // The reported bug: on a product page, open a card from "Cards in this product" (a `?card=`
  // modal over this page) and close it — the back link became `<this page>?card=<id>` and
  // re-opened the modal. It must stay on the page the product was reached from.
  it('ignores opening and closing a card modal on the product page', async () => {
    const { router, read } = await mountProductPage('/sealed/mtg/products?page=2')
    const before = read()
    expect(before).toEqual({ to: '/sealed/mtg/products?page=2', label: 'Sealed products' })
    await router.push({ query: { card: 'dummy-card' } })
    await nextTick()
    expect(read()).toEqual(before)
    await router.push({ query: { q: 't:creature', sort: 'name:asc' } })
    await nextTick()
    expect(read()).toEqual(before)
    router.options.history.destroy()
  })

  it('points at the previous product after a product → product hop', async () => {
    const { router, read } = await mountProductPage('/sealed/mtg')
    await router.push('/sealed/mtg/child-product')
    await nextTick()
    expect(read()).toEqual({ to: '/sealed/mtg/dummy-product', label: 'Sealed product' })
    router.options.history.destroy()
  })
})
