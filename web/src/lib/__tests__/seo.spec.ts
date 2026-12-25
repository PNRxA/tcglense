import { afterEach, describe, expect, it } from 'vitest'
import { defineComponent, effectScope, h, nextTick, ref } from 'vue'
import { flushPromises, mount } from '@vue/test-utils'
import { createMemoryHistory, createRouter, RouterView } from 'vue-router'
import { DEFAULT_OG_IMAGE, SITE_DESCRIPTION, SITE_NAME, usePageMeta } from '../seo'
import { absoluteUrl, setPublicSiteUrl } from '../siteUrl'

// Read the current value of a managed head tag, or null if absent.
function meta(attr: 'name' | 'property', key: string): string | null {
  return document.head.querySelector(`meta[${attr}="${key}"]`)?.getAttribute('content') ?? null
}
function canonical(): string | null {
  return document.head.querySelector('link[rel="canonical"]')?.getAttribute('href') ?? null
}
function jsonLd(): string | null {
  return document.head.querySelector('script[type="application/ld+json"]')?.textContent ?? null
}

// Run the composable inside an effect scope so watchEffect / onScopeDispose behave
// as they would in a mounted component. Returns the scope so tests can stop it.
function run(options: Parameters<typeof usePageMeta>[0]) {
  const scope = effectScope()
  scope.run(() => usePageMeta(options))
  return scope
}

afterEach(() => {
  // Reset the document head between tests (jsdom persists it across cases).
  document.head.querySelectorAll('meta, link[rel="canonical"], script').forEach((el) => el.remove())
  document.title = ''
})

describe('usePageMeta', () => {
  it('sets the title, description, canonical, and og/twitter tags', () => {
    run({ title: 'All cards', description: 'Every card', canonicalPath: '/cards/mtg' })

    expect(document.title).toBe(`All cards · ${SITE_NAME}`)
    expect(meta('name', 'description')).toBe('Every card')
    expect(meta('name', 'robots')).toBe('index, follow')
    expect(canonical()).toBe(`${window.location.origin}/cards/mtg`)

    expect(meta('property', 'og:title')).toBe('All cards')
    expect(meta('property', 'og:description')).toBe('Every card')
    expect(meta('property', 'og:type')).toBe('website')
    expect(meta('property', 'og:url')).toBe(`${window.location.origin}/cards/mtg`)
    expect(meta('property', 'og:site_name')).toBe(SITE_NAME)
    // No page-specific image → the branded default banner on a large summary card.
    expect(meta('name', 'twitter:card')).toBe('summary_large_image')
    expect(meta('property', 'og:image')).toBe(absoluteUrl(DEFAULT_OG_IMAGE))
    expect(meta('name', 'twitter:image')).toBe(absoluteUrl(DEFAULT_OG_IMAGE))
  })

  it('moves the canonical and og URLs to the public site URL once the config names one', async () => {
    run({ title: 'All cards', canonicalPath: '/cards/mtg' })
    try {
      setPublicSiteUrl('https://cards.example')
      await nextTick()
      expect(canonical()).toBe('https://cards.example/cards/mtg')
      expect(meta('property', 'og:url')).toBe('https://cards.example/cards/mtg')
      expect(meta('property', 'og:image')).toBe(`https://cards.example${DEFAULT_OG_IMAGE}`)
    } finally {
      setPublicSiteUrl(null)
    }
  })

  it('falls back to the site name and description when omitted', () => {
    run({})
    expect(document.title).toBe(SITE_NAME)
    expect(meta('name', 'description')).toBe(SITE_DESCRIPTION)
    expect(meta('property', 'og:title')).toBe(SITE_NAME)
  })

  it('marks noindex pages', () => {
    run({ title: 'Sign in', noindex: true })
    expect(meta('name', 'robots')).toBe('noindex, nofollow')
  })

  it('emits a large image card and structured data when given an image + json-ld', () => {
    run({
      title: 'Sol Ring',
      image: 'https://cdn.example.com/sol-ring.png',
      type: 'product',
      jsonLd: { '@type': 'Product', name: 'Sol Ring' },
    })

    expect(meta('property', 'og:type')).toBe('product')
    expect(meta('property', 'og:image')).toBe('https://cdn.example.com/sol-ring.png')
    expect(meta('name', 'twitter:card')).toBe('summary_large_image')
    expect(meta('name', 'twitter:image')).toBe('https://cdn.example.com/sol-ring.png')
    expect(JSON.parse(jsonLd() ?? '{}')).toMatchObject({ '@type': 'Product', name: 'Sol Ring' })
  })

  it('reacts to changing inputs', async () => {
    const title = ref('First')
    run({ title: () => title.value, canonicalPath: () => '/cards/mtg' })
    expect(document.title).toBe(`First · ${SITE_NAME}`)

    title.value = 'Second'
    await nextTick()
    expect(document.title).toBe(`Second · ${SITE_NAME}`)
    expect(meta('property', 'og:title')).toBe('Second')
  })

  it('resets to the default banner and clears structured data when the view unmounts', () => {
    const scope = run({
      title: 'Sol Ring',
      image: 'https://cdn.example.com/sol-ring.png',
      jsonLd: { '@type': 'Product', name: 'Sol Ring' },
    })
    // The card art overrides the default banner while the card view is mounted.
    expect(meta('property', 'og:image')).toBe('https://cdn.example.com/sol-ring.png')
    expect(jsonLd()).not.toBeNull()

    scope.stop()
    // On unmount the preview falls back to the site-wide banner (not the stale art),
    // and the page-specific structured data is dropped.
    expect(meta('property', 'og:image')).toBe(absoluteUrl(DEFAULT_OG_IMAGE))
    expect(meta('name', 'twitter:image')).toBe(absoluteUrl(DEFAULT_OG_IMAGE))
    expect(jsonLd()).toBeNull()
  })
})

// The server emits the first request's `<head>` itself (title, description, robots, canonical,
// og:*/twitter:*, one JSON-LD script), marking the per-page optional tags (robots, canonical,
// og:url, JSON-LD) `data-managed="seo"`. `usePageMeta` must adopt those tags in place — exactly
// one of each afterwards, never an appended duplicate — and drop a managed one the next view
// doesn't set.
describe('usePageMeta over a server-emitted head', () => {
  const SERVER_HEAD = `
    <title>Sol Ring · TCGLense</title>
    <meta name="description" content="Server description">
    <meta name="robots" content="index, follow" data-managed="seo">
    <link rel="canonical" href="https://tcglense.example/cards/mtg/cards/1" data-managed="seo">
    <meta property="og:site_name" content="TCGLense">
    <meta property="og:type" content="product">
    <meta property="og:title" content="Sol Ring">
    <meta property="og:description" content="Server description">
    <meta property="og:url" content="https://tcglense.example/cards/mtg/cards/1" data-managed="seo">
    <meta property="og:image" content="https://cdn.example.com/sol-ring.png">
    <meta name="twitter:card" content="summary_large_image">
    <meta name="twitter:title" content="Sol Ring">
    <meta name="twitter:description" content="Server description">
    <meta name="twitter:image" content="https://cdn.example.com/sol-ring.png">
    <script type="application/ld+json" data-managed="seo">{"@type":"Product","name":"Sol Ring"}</script>
  `
  const SINGLE_TAGS = [
    'title',
    'meta[name="description"]',
    'meta[name="robots"]',
    'meta[property="og:site_name"]',
    'meta[property="og:type"]',
    'meta[property="og:title"]',
    'meta[property="og:description"]',
    'meta[property="og:image"]',
    'meta[name="twitter:card"]',
    'meta[name="twitter:title"]',
    'meta[name="twitter:description"]',
    'meta[name="twitter:image"]',
  ]
  const PER_PAGE_TAGS = [
    'link[rel="canonical"]',
    'meta[property="og:url"]',
    'script[type="application/ld+json"]',
  ]
  const count = (selector: string) => document.head.querySelectorAll(selector).length

  // Counts keyed by selector, so a failure names the tag that was doubled or missing.
  const counts = (selectors: string[]) =>
    Object.fromEntries(selectors.map((selector) => [selector, count(selector)]))

  function expectExactlyOne(selectors: string[]) {
    expect(counts(selectors)).toEqual(Object.fromEntries(selectors.map((s) => [s, 1])))
  }

  function expectNone(selectors: string[]) {
    expect(counts(selectors)).toEqual(Object.fromEntries(selectors.map((s) => [s, 0])))
  }

  afterEach(() => {
    document.head.querySelectorAll('title').forEach((el) => el.remove())
  })

  it('updates every server-emitted tag in place without appending a duplicate', () => {
    document.head.innerHTML = SERVER_HEAD
    const scope = run({
      title: 'Sol Ring',
      description: 'Client description',
      canonicalPath: '/cards/mtg/cards/1',
      image: 'https://cdn.example.com/sol-ring.png',
      type: 'product',
      jsonLd: { '@type': 'Product', name: 'Sol Ring', sku: '1' },
    })

    expectExactlyOne([...SINGLE_TAGS, ...PER_PAGE_TAGS])
    expect(document.title).toBe(`Sol Ring · ${SITE_NAME}`)
    expect(meta('name', 'description')).toBe('Client description')
    expect(canonical()).toBe(`${window.location.origin}/cards/mtg/cards/1`)
    expect(meta('property', 'og:url')).toBe(`${window.location.origin}/cards/mtg/cards/1`)
    expect(JSON.parse(jsonLd() ?? '{}')).toMatchObject({ sku: '1' })
    scope.stop()
  })

  it('removes the managed per-page tags when the next view does not set them', () => {
    document.head.innerHTML = SERVER_HEAD
    // The first view adopts the server head…
    const card = run({
      title: 'Sol Ring',
      canonicalPath: '/cards/mtg/cards/1',
      jsonLd: { '@type': 'Product', name: 'Sol Ring' },
    })
    expectExactlyOne([...SINGLE_TAGS, ...PER_PAGE_TAGS])
    // …then a route change unmounts it and mounts a view with no canonical or JSON-LD.
    card.stop()
    const signIn = run({ title: 'Sign in', noindex: true })

    expectExactlyOne(SINGLE_TAGS)
    expectNone(PER_PAGE_TAGS)
    expect(meta('name', 'robots')).toBe('noindex, nofollow')
    expect(document.title).toBe(`Sign in · ${SITE_NAME}`)
    signIn.stop()
  })

  it('drops the server-emitted optional tags when the very first view does not set them', () => {
    document.head.innerHTML = SERVER_HEAD
    const scope = run({ title: 'Settings', noindex: true })
    expectExactlyOne(SINGLE_TAGS)
    expectNone(PER_PAGE_TAGS)
    expect(meta('name', 'robots')).toBe('noindex, nofollow')
    scope.stop()
  })

  it('collapses doubled tags to exactly one', () => {
    // The server's head plus a second copy of everything (e.g. the index.html baseline left
    // in alongside the injected tags).
    document.head.innerHTML = SERVER_HEAD + SERVER_HEAD
    const scope = run({
      title: 'Sol Ring',
      canonicalPath: '/cards/mtg/cards/1',
      jsonLd: { '@type': 'Product', name: 'Sol Ring' },
    })
    expectExactlyOne([...SINGLE_TAGS, ...PER_PAGE_TAGS])
    expect(document.title).toBe(`Sol Ring · ${SITE_NAME}`)
    scope.stop()

    // Clearing an optional tag removes every managed copy, not just the first.
    document.head.innerHTML = SERVER_HEAD + SERVER_HEAD
    const bare = run({})
    expectNone(PER_PAGE_TAGS)
    bare.stop()
  })

  it('keeps exactly one of each tag across real router navigations', async () => {
    document.head.innerHTML = SERVER_HEAD
    const CardPage = defineComponent({
      setup() {
        usePageMeta({
          title: 'Sol Ring',
          canonicalPath: '/cards/mtg/cards/1',
          jsonLd: { '@type': 'Product', name: 'Sol Ring' },
        })
        return () => h('p', 'card')
      },
    })
    const PlainPage = defineComponent({
      setup() {
        usePageMeta({ title: 'Life counter' })
        return () => h('p', 'plain')
      },
    })
    const router = createRouter({
      history: createMemoryHistory(),
      routes: [
        { path: '/card', component: CardPage },
        { path: '/plain', component: PlainPage },
      ],
    })
    await router.push('/card')
    const wrapper = mount(defineComponent({ render: () => h(RouterView) }), {
      global: { plugins: [router] },
    })
    await flushPromises()
    expectExactlyOne([...SINGLE_TAGS, ...PER_PAGE_TAGS])

    await router.push('/plain')
    await flushPromises()
    expectExactlyOne(SINGLE_TAGS)
    expectNone(PER_PAGE_TAGS)
    expect(document.title).toBe(`Life counter · ${SITE_NAME}`)

    await router.push('/card')
    await flushPromises()
    expectExactlyOne([...SINGLE_TAGS, ...PER_PAGE_TAGS])
    wrapper.unmount()
  })
})
