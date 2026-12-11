import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { enableAutoUnmount, flushPromises, mount } from '@vue/test-utils'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { createMemoryHistory, createRouter, type Router } from 'vue-router'
import { createPinia } from 'pinia'
import { toValue } from 'vue'
import type { KeywordEntry, RuleLookup, RulesResponse, RulesSource } from '@/lib/api'

// The rules pages (issue #761) and the keyword page's rule link, mounted over a real query
// client and router with the fetchers mocked at the `@/lib/api` seam — so the composables
// (`useRules`, `useKeywords`), the `?q=` URL sync and the 404 handling are the real ones.
const api = vi.hoisted(() => ({
  getRules: vi.fn<typeof import('@/lib/api').getRules>(),
  getRule: vi.fn<typeof import('@/lib/api').getRule>(),
  getKeywords: vi.fn<typeof import('@/lib/api').getKeywords>(),
  previewCards: vi.fn<typeof import('@/lib/api').previewCards>(),
}))

vi.mock('@/lib/api', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/api')>()),
  ...api,
  listGames: () =>
    Promise.resolve({
      data: [{ id: 'mtg', name: 'Magic: The Gathering', publisher: 'Wizards of the Coast' }],
    }),
}))
vi.mock('@/lib/seo', () => ({ usePageMeta: vi.fn<() => void>() }))

import { ApiError } from '@/lib/api'
import { usePageMeta } from '@/lib/seo'
import KeywordView from '@/views/KeywordView.vue'
import RuleView from '@/views/RuleView.vue'
import RulesView from '@/views/RulesView.vue'

enableAutoUnmount(afterEach)

const source: RulesSource = {
  name: 'Magic: The Gathering Comprehensive Rules',
  publisher: 'Wizards of the Coast',
  url: 'https://magic.wizards.com/en/rules',
}

function contents(over: Partial<RulesResponse> = {}): RulesResponse {
  return {
    effective_date: '2026-11-06',
    source,
    sections: [
      {
        number: '7',
        text: 'Additional Rules',
        rules: [
          { number: '701', text: 'Keyword Actions' },
          { number: '702', text: 'Keyword Abilities' },
        ],
      },
    ],
    query: null,
    total: null,
    data: [],
    ...over,
  }
}

const layersSearch = contents({
  query: 'layers',
  total: 26,
  data: [
    {
      number: null,
      term: 'Layer',
      kind: 'glossary',
      text: 'A system used to determine in which order continuous effects are applied. See rule 613.',
      heading: false,
      examples: [],
      ancestors: [],
      child_count: 0,
    },
    {
      number: '613.1a',
      term: null,
      kind: 'sub_subrule',
      text: 'Layer 1: Rules and effects that modify copiable values are applied.',
      heading: false,
      examples: ['A copy effect applies first.'],
      ancestors: [
        { number: '6', kind: 'section', text: 'Spells, Abilities, and Effects', heading: true },
        { number: '613', kind: 'rule', text: 'Interaction of Continuous Effects', heading: true },
      ],
      child_count: 0,
    },
  ],
})

function trampleLookup(): RuleLookup {
  return {
    effective_date: '2026-11-06',
    source,
    rule: {
      number: '702.19',
      kind: 'subrule',
      text: 'Trample',
      heading: true,
      examples: [],
      child_count: 2,
    },
    ancestors: [
      { number: '7', kind: 'section', text: 'Additional Rules', heading: true },
      { number: '702', kind: 'rule', text: 'Keyword Abilities', heading: true },
    ],
    previous: '702.18b',
    next: '702.19a',
    children: [
      {
        number: '702.19a',
        kind: 'sub_subrule',
        text: 'Trample is a static ability. (See rule 510, “Combat Damage Step.”)',
        heading: false,
        examples: [],
        child_count: 0,
      },
      {
        number: '702.19b',
        kind: 'sub_subrule',
        text: 'The controller of an attacking creature with trample first assigns damage.',
        heading: false,
        examples: ['A 6/6 green creature with trample is blocked.'],
        child_count: 0,
      },
    ],
    descendants_omitted: false,
  }
}

function subruleLookup(): RuleLookup {
  const parent = trampleLookup()
  return {
    ...parent,
    rule: parent.children[1]!,
    ancestors: [
      ...parent.ancestors,
      { number: '702.19', kind: 'subrule', text: 'Trample', heading: true },
    ],
    previous: '702.19a',
    next: '702.19c',
    children: [],
  }
}

let router: Router

async function mountAt(path: string, component: unknown) {
  router = createRouter({
    history: createMemoryHistory(),
    routes: [
      { path: '/rules', component: { template: '<div />' } },
      { path: '/rules/:game', component: RulesView, props: true },
      { path: '/rules/:game/:number', component: RuleView, props: true },
      { path: '/keywords/:game', component: { template: '<div />' } },
      { path: '/keywords/:game/:slug', component: KeywordView, props: true },
      { path: '/cards/:game/cards', component: { template: '<div />' } },
      { path: '/:rest(.*)*', component: { template: '<div />' } },
    ],
  })
  await router.push(path)
  await router.isReady()
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  const route = router.currentRoute.value
  const wrapper = mount(component as never, {
    props: route.params as never,
    global: { plugins: [router, createPinia(), [VueQueryPlugin, { queryClient }]] },
  })
  await flushPromises()
  return wrapper
}

beforeEach(() => {
  vi.clearAllMocks()
  api.getRules.mockImplementation((_game, params) =>
    Promise.resolve(params?.q ? layersSearch : contents()),
  )
  api.previewCards.mockResolvedValue({ data: [], has_more: false })
})

describe('RulesView', () => {
  it('shows the attribution, effective date and the table of contents', async () => {
    const wrapper = await mountAt('/rules/mtg', RulesView)
    expect(api.getRules).toHaveBeenCalledWith('mtg', { q: '', limit: 25 }, expect.anything())
    const text = wrapper.text()
    expect(text).toContain('November 6, 2026')
    expect(text).toContain('Wizards of the Coast')
    expect(text).toContain('unofficial')
    expect(wrapper.find('a[href="https://magic.wizards.com/en/rules"]').exists()).toBe(true)
    expect(wrapper.find('a[href="/rules/mtg/7"]').text()).toContain('Additional Rules')
    expect(wrapper.find('a[href="/rules/mtg/702"]').text()).toContain('Keyword Abilities')
  })

  it('renders ranked hits for ?q=, a glossary term labelled as such', async () => {
    const wrapper = await mountAt('/rules/mtg?q=layers', RulesView)
    expect(api.getRules).toHaveBeenCalledWith('mtg', { q: 'layers', limit: 25 }, expect.anything())
    const text = wrapper.text()
    expect(text).toContain('Showing the best 2 of 26 matches for “layers”')
    const items = wrapper.findAll('article')
    expect(items[0]!.text()).toContain('Glossary')
    expect(items[0]!.text()).toContain('Layer')
    // The cross-reference inside the definition is a link.
    expect(items[0]!.find('a[href="/rules/mtg/613"]').exists()).toBe(true)
    expect(items[1]!.find('a[href="/rules/mtg/613.1a"]').exists()).toBe(true)
    expect(items[1]!.text()).toContain('613 Interaction of Continuous Effects')
    expect(items[1]!.find('details').text()).toContain('1 example')
    // The contents give way to the results.
    expect(wrapper.find('nav[aria-label="Rules contents"]').exists()).toBe(false)
  })

  it('keeps a game with no rules out of the index', async () => {
    api.getRules.mockRejectedValue(new ApiError('no comprehensive rules', 404))
    const wrapper = await mountAt('/rules/nope', RulesView)
    expect(wrapper.text()).toContain('No Comprehensive Rules for this game yet.')
    // The soft-404 signal (`robots: noindex, nofollow`) and no canonical to a missing page.
    const meta = vi.mocked(usePageMeta).mock.lastCall![0]!
    expect(toValue(meta.noindex)).toBe(true)
    expect(toValue(meta.canonicalPath)).toBeUndefined()
  })

  it('indexes a game that has rules, canonical to the hub', async () => {
    await mountAt('/rules/mtg?q=layers', RulesView)
    const meta = vi.mocked(usePageMeta).mock.lastCall![0]!
    expect(toValue(meta.noindex)).toBe(false)
    expect(toValue(meta.canonicalPath)).toBe('/rules/mtg')
  })

  it('commits the search box into ?q= after the debounce', async () => {
    vi.useFakeTimers()
    try {
      const wrapper = await mountAt('/rules/mtg', RulesView)
      await wrapper.find('input').setValue('layers')
      vi.advanceTimersByTime(350)
      await flushPromises()
      expect(router.currentRoute.value.query.q).toBe('layers')
    } finally {
      vi.useRealTimers()
    }
  })
})

describe('RuleView', () => {
  it('shows the breadcrumb, children in order and previous/next', async () => {
    api.getRule.mockResolvedValue(trampleLookup())
    const wrapper = await mountAt('/rules/mtg/702.19', RuleView)
    expect(api.getRule).toHaveBeenCalledWith('mtg', '702.19', expect.anything())

    const crumbs = wrapper.find('nav[aria-label="Breadcrumb"]')
    expect(crumbs.find('a[href="/rules/mtg"]').exists()).toBe(true)
    expect(crumbs.find('a[href="/rules/mtg/7"]').text()).toBe('7 Additional Rules')
    expect(crumbs.find('a[href="/rules/mtg/702"]').text()).toBe('702 Keyword Abilities')
    expect(crumbs.text()).toContain('702.19 Trample')

    expect(wrapper.find('h1').text()).toContain('702.19')
    expect(wrapper.find('h1').text()).toContain('Trample')
    const children = wrapper.findAll('section ol > li')
    expect(children.map((li) => li.attributes('class') ?? '')).toHaveLength(2)
    expect(children[0]!.find('[id="702.19a"]').exists()).toBe(true)
    expect(children[0]!.find('a[href="/rules/mtg/510"]').exists()).toBe(true)
    expect(children[1]!.text()).toContain('Example: A 6/6 green creature')

    const pager = wrapper.find('nav[aria-label="Previous and next rule"]')
    expect(pager.find('a[href="/rules/mtg/702.18b"]').exists()).toBe(true)
    expect(pager.find('a[href="/rules/mtg/702.19a"]').exists()).toBe(true)
    expect(wrapper.text()).toContain('November 6, 2026')
  })

  it('shows a lettered subrule with a link up to its parent', async () => {
    api.getRule.mockResolvedValue(subruleLookup())
    const wrapper = await mountAt('/rules/mtg/702.19b', RuleView)
    expect(wrapper.find('h1').text()).toBe('Rule 702.19b')
    expect(wrapper.text()).toContain('first assigns damage')
    const up = wrapper.find('header').find('a[href="/rules/mtg/702.19"]')
    expect(up.text()).toContain('Part of 702.19 Trample')
  })

  it('offers an expandable child when descendants were omitted', async () => {
    api.getRule.mockResolvedValue({
      ...trampleLookup(),
      rule: {
        number: '702',
        kind: 'rule',
        text: 'Keyword Abilities',
        heading: true,
        examples: [],
        child_count: 1,
      },
      ancestors: [{ number: '7', kind: 'section', text: 'Additional Rules', heading: true }],
      children: [
        {
          number: '702.19',
          kind: 'subrule',
          text: 'Trample',
          heading: true,
          examples: [],
          child_count: 7,
        },
      ],
      descendants_omitted: true,
    } satisfies RuleLookup)
    const wrapper = await mountAt('/rules/mtg/702', RuleView)
    expect(wrapper.text()).toContain('Each of these opens to read its own subrules.')
    expect(wrapper.text()).toContain('7 subrules')
  })

  it('shows a not-found state for an unknown number', async () => {
    api.getRule.mockRejectedValue(new ApiError('rule not found', 404))
    const wrapper = await mountAt('/rules/mtg/999.9', RuleView)
    expect(wrapper.find('h1').text()).toBe('Rule not found')
    expect(wrapper.text()).toContain('“999.9”')
    expect(wrapper.find('a[href="/rules/mtg"]').exists()).toBe(true)
  })

  it('replaces a non-canonical spelling with the canonical URL', async () => {
    api.getRule.mockResolvedValue(subruleLookup())
    await mountAt('/rules/mtg/702.19B', RuleView)
    await flushPromises()
    expect(router.currentRoute.value.path).toBe('/rules/mtg/702.19b')
  })

  it('keeps the hash and query on the canonicalising replace', async () => {
    api.getRule.mockResolvedValue(subruleLookup())
    await mountAt('/rules/mtg/702.19B?from=search#702.19b', RuleView)
    await flushPromises()
    expect(router.currentRoute.value.path).toBe('/rules/mtg/702.19b')
    expect(router.currentRoute.value.hash).toBe('#702.19b')
    expect(router.currentRoute.value.query).toEqual({ from: 'search' })
  })

  it('looks up the hash as vue-router decoded it, never decoding twice', async () => {
    api.getRule.mockResolvedValue(trampleLookup())
    const lookups = vi.spyOn(document, 'getElementById')
    const errors: unknown[] = []
    try {
      router = createRouter({
        history: createMemoryHistory(),
        routes: [{ path: '/rules/:game/:number', component: RuleView, props: true }],
      })
      // `#%25` is a literal `%` once decoded; a second decode would throw a URIError.
      await router.push('/rules/mtg/702.19#%25')
      await router.isReady()
      expect(router.currentRoute.value.hash).toBe('#%')
      const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
      mount(RuleView, {
        props: { game: 'mtg', number: '702.19' },
        global: {
          plugins: [router, createPinia(), [VueQueryPlugin, { queryClient }]],
          config: { errorHandler: (error) => void errors.push(error) },
        },
      })
      await flushPromises()
      await flushPromises()
      expect(errors).toEqual([])
      expect(lookups).toHaveBeenCalledWith('%')
    } finally {
      lookups.mockRestore()
    }
  })

  it('scrolls a deep-linked child into view once the lookup lands', async () => {
    api.getRule.mockResolvedValue(trampleLookup())
    const scrolled: string[] = []
    const original = Element.prototype.scrollIntoView
    Element.prototype.scrollIntoView = function (this: Element) {
      scrolled.push(this.id)
    }
    try {
      router = createRouter({
        history: createMemoryHistory(),
        routes: [{ path: '/rules/:game/:number', component: RuleView, props: true }],
      })
      await router.push('/rules/mtg/702.19#702.19b')
      await router.isReady()
      const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
      mount(RuleView, {
        props: { game: 'mtg', number: '702.19' },
        attachTo: document.body,
        global: { plugins: [router, createPinia(), [VueQueryPlugin, { queryClient }]] },
      })
      await flushPromises()
      await flushPromises()
      expect(scrolled).toEqual(['702.19b'])
    } finally {
      Element.prototype.scrollIntoView = original
    }
  })
})

describe('KeywordView rule link', () => {
  function keyword(rule: string | null): KeywordEntry {
    return {
      name: 'Trample',
      slug: 'trample',
      kind: 'ability',
      text: 'This creature can deal excess combat damage.',
      parameterized: false,
      match_mode: 'anywhere',
      rule,
    }
  }

  it('links the keyword to its rule when it has one', async () => {
    api.getKeywords.mockResolvedValue({ data: [keyword('702.19')] })
    const wrapper = await mountAt('/keywords/mtg/trample', KeywordView)
    expect(wrapper.find('a[href="/rules/mtg/702.19"]').text()).toBe('Rule 702.19')
  })

  it('shows no rule link when the keyword has none', async () => {
    api.getKeywords.mockResolvedValue({ data: [keyword(null)] })
    const wrapper = await mountAt('/keywords/mtg/trample', KeywordView)
    expect(wrapper.text()).toContain('Trample')
    expect(wrapper.find('a[href^="/rules/"]').exists()).toBe(false)
  })
})
