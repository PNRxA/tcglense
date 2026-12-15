import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { defineComponent, type Ref } from 'vue'
import { enableAutoUnmount, flushPromises, mount, type VueWrapper } from '@vue/test-utils'
import { createMemoryHistory, createRouter, type Router } from 'vue-router'
import { createPinia } from 'pinia'
import type { CardSet, PreconDeck, Product, ReleaseCalendar, ReleaseWindow } from '@/lib/api'
import { RELEASE_HEADS_UP_PATH, SALE_TIME_UNKNOWN_NOTE } from '@/lib/releases'
import { Select } from '@/components/ui/select'

// The month sections, the entries inside them and the links they carry are what the page is
// for; the calendar query is mocked at the composable seam so the test pins the rendering, not
// fetch — the window navigation (`useReleaseCalendarNav`) and the type filter
// (`useReleaseTypeFilter`) are the real ones, over a mocked set list, so the param → window →
// request chain and the `?type=` → rendered sections chain are exercised end to end.
const state = vi.hoisted(() => ({
  calendar: undefined as ReleaseCalendar | undefined,
  isPending: false,
  isError: false,
  sets: undefined as { released_at: string | null }[] | undefined,
  // The set list's refs as the view got them, so a test can settle it after mount.
  setsQuery: undefined as
    | { data: Ref<{ data: { released_at: string | null }[] } | undefined>; isPending: Ref<boolean> }
    | undefined,
  window: undefined as Ref<ReleaseWindow> | undefined,
  enabled: undefined as Ref<boolean> | undefined,
  // The calendar query's own pending flag, so a test can flip it when the route moves.
  pending: undefined as Ref<boolean> | undefined,
}))

vi.mock('@/composables/useCatalog', async () => {
  const { ref: vueRef } = await import('vue')
  return {
    useGamesQuery: () => ({ data: vueRef({ data: [{ id: 'mtg', name: 'Magic' }] }) }),
    useGameName: () => vueRef('Magic'),
    useUnknownGame: () => vueRef(false),
    // Pending until a test hands it sets (or settles it itself).
    useSetsQuery: () => {
      state.setsQuery = {
        data: vueRef(state.sets ? { data: state.sets } : undefined),
        isPending: vueRef(!state.sets),
      }
      return state.setsQuery
    },
  }
})

vi.mock('@/composables/useReleases', async (importOriginal) => {
  const { computed, ref: vueRef } = await import('vue')
  const actual = await importOriginal<typeof import('@/composables/useReleases')>()
  return {
    useReleaseCalendarNav: actual.useReleaseCalendarNav,
    useReleaseTypeFilter: actual.useReleaseTypeFilter,
    useReleaseCalendarQuery: (
      _game: unknown,
      window: Ref<ReleaseWindow>,
      enabled?: Ref<boolean>,
    ) => {
      state.window = window
      state.enabled = enabled
      const pending = vueRef(state.isPending)
      state.pending = pending
      // A held (disabled) query has no data yet and is pending, as vue-query's is.
      const held = computed(() => enabled?.value === false)
      return {
        data: computed(() => (held.value ? undefined : state.calendar)),
        isPending: computed(() => held.value || pending.value),
        isError: computed(() => !held.value && state.isError),
      }
    },
  }
})

vi.mock('@/lib/seo', () => ({ usePageMeta: vi.fn<() => void>() }))

import ReleaseCalendarView from '@/views/ReleaseCalendarView.vue'

// A mounted countdown holds the module-level `useNow` interval; unmount after every test so a
// failing one can't leak it into the next.
enableAutoUnmount(afterEach)

function calendarSet(code: string, name: string, released_at: string): CardSet {
  return {
    code,
    name,
    set_type: 'expansion',
    released_at,
    card_count: 281,
    icon_svg_uri: null,
    parent_set_code: null,
    has_drops: false,
    drop_noun: null,
    has_subtypes: false,
  }
}

const Stub = defineComponent({ template: '<div />' })

let router: Router
let mounted: VueWrapper[] = []

// The reader's "hide empty months" preference (on by default) lives in localStorage; a test
// about the off state sets it before mounting, as a returning reader's stored choice would.
const HIDE_EMPTY_KEY = 'tcglense_releases_hide_empty'
function showEmptyMonths() {
  localStorage.setItem(HIDE_EMPTY_KEY, '0')
}

async function mountView(path = '/releases/mtg', { attach = false } = {}) {
  router = createRouter({
    history: createMemoryHistory(),
    routes: [
      { path: '/', component: Stub },
      { path: '/releases', component: Stub },
      { path: '/releases/:game', component: ReleaseCalendarView, props: true },
      { path: '/cards/:game/sets/:code', component: Stub },
      { path: '/decks/:game/precons/:slug', component: Stub },
      { path: '/decks/:game/precons/sets/:code', component: Stub },
      { path: '/sealed/:game/sets/:code', component: Stub },
      { path: '/sealed/:game/:id', component: Stub },
      { path: '/alerts', component: Stub },
    ],
  })
  await router.push(path)
  await router.isReady()
  const wrapper = mount(ReleaseCalendarView, {
    props: { game: 'mtg' },
    global: { plugins: [router, createPinia()] },
    ...(attach ? { attachTo: document.body } : {}),
  })
  mounted.push(wrapper)
  await flushPromises()
  return wrapper
}

describe('ReleaseCalendarView', () => {
  beforeEach(() => {
    // Pin "today" so the window, the "this month" badge and the tense are deterministic.
    vi.useFakeTimers({ toFake: ['Date'] })
    vi.setSystemTime(new Date(2026, 8, 8))
    state.calendar = undefined
    state.isPending = false
    state.isError = false
    state.sets = undefined
    state.setsQuery = undefined
    state.window = undefined
    state.enabled = undefined
    state.pending = undefined
    localStorage.clear()
  })
  afterEach(() => {
    for (const wrapper of mounted) wrapper.unmount()
    mounted = []
    vi.useRealTimers()
  })

  it('renders month sections with each entry linked to its page and what it ships', async () => {
    state.calendar = {
      from: '2026-08-01',
      to: '2026-10-31',
      sets: [
        {
          set: calendarSet('blb', 'Bloomburrow', '2026-08-02'),
          released_at: '2026-08-02',
          secret_lair: false,
          precons: [
            { slug: 'squirreled-away-blc', name: 'Squirreled Away', deck_type: 'Commander Deck' },
          ] as PreconDeck[],
          products: [
            { id: '5551', name: 'Bloomburrow Bundle', product_type: 'bundle' },
          ] as Product[],
        },
        {
          set: calendarSet('slz', 'The Zeta Set', '2026-09-02'),
          released_at: '2026-09-02',
          secret_lair: true,
          precons: [],
          products: [],
        },
      ],
      secret_lair_drops: [
        {
          slug: 'wild-in-bloom',
          title: 'Wild in Bloom',
          set_code: 'sld',
          released_at: '2026-09-25',
          products: [],
          sale: null,
          sale_time_unknown: false,
        },
      ],
    }
    // Empty months shown (the preference off): an empty October renders as a fact.
    showEmptyMonths()
    const wrapper = await mountView()

    expect(wrapper.find('h1').text()).toContain('Magic release calendar')
    // Three months of window, all present and newest first — October has nothing and says so.
    const sections = wrapper.findAll('section')
    expect(sections).toHaveLength(3)
    expect(sections.map((section) => section.attributes('id'))).toEqual([
      'releases-2026-10',
      'releases-2026-09',
      'releases-2026-08',
    ])
    expect(sections[0]!.text()).toContain('Nothing in the catalog for this month yet')
    expect(sections[1]!.text()).toContain('This month')
    expect(sections[2]!.text()).not.toContain('This month')

    // September splits into its two groups — The Zeta Set is the API's own Secret Lair set, so
    // it sits with the drop; August has sets only, so it has no Secret Lair group at all.
    const september = sections[1]!
    expect(september.find('[data-group="sets"]').exists()).toBe(false)
    const secretLair = september.get('[data-group="secret-lair"]')
    expect(secretLair.find('h3').text()).toContain('Secret Lair')
    expect(secretLair.findAll('article')).toHaveLength(2)
    expect(september.text()).toContain('2 Secret Lair')
    const august = sections[2]!
    expect(august.get('[data-group="sets"]').text()).toContain('Bloomburrow')
    expect(august.find('[data-group="secret-lair"]').exists()).toBe(false)
    expect(august.text()).toContain('1 set')

    // Entries link to the pages they already have, and are classified as the heads-ups would.
    expect(wrapper.find('a[href="/cards/mtg/sets/blb"]').text()).toBe('Bloomburrow')
    expect(wrapper.find('a[href="/cards/mtg/sets/slz"]').exists()).toBe(true)
    expect(sections[1]!.text()).toContain('Secret Lair set')
    expect(wrapper.find('a[href="/cards/mtg/sets/sld?drop=Wild+in+Bloom"]').text()).toBe(
      'Wild in Bloom',
    )
    expect(sections[1]!.text()).toContain('Secret Lair drop')

    // What the set ships, nested and linked — collapsed behind its count until opened.
    const ships = august.get('button[aria-expanded="false"]')
    expect(ships.text()).toContain('1 preconstructed deck · 1 sealed product')
    expect(wrapper.find('a[href="/sealed/mtg/5551"]').exists()).toBe(false)
    await ships.trigger('click')
    expect(wrapper.find('a[href="/decks/mtg/precons/squirreled-away-blc"]').text()).toContain(
      'Squirreled Away',
    )
    expect(wrapper.find('a[href="/sealed/mtg/5551"]').text()).toContain('Bloomburrow Bundle')

    // Tense follows the pinned clock: August landed, the drop is still due.
    expect(sections[2]!.text()).toContain('Released')
    expect(sections[1]!.text()).toContain('Releases')

    // The navigator's chips jump to the sections in view, newest first, marking this month.
    const chips = wrapper.findAll('nav[aria-label="Release calendar months"] li a')
    expect(chips.map((chip) => chip.attributes('href'))).toEqual([
      '#releases-2026-10',
      '#releases-2026-09',
      '#releases-2026-08',
    ])
    expect(chips[1]!.attributes('aria-current')).toBe('date')

    // The header counts and the bridge to the subscription.
    expect(wrapper.text()).toContain('3 releases')
    expect(wrapper.text()).toContain('1 upcoming')
    expect(wrapper.find(`a[href="${RELEASE_HEADS_UP_PATH}"]`).text()).toContain('Get a heads-up')

    // A fact page: nothing here words a preview.
    const text = wrapper.text().toLowerCase()
    expect(text).not.toContain('spoiler')
    expect(text).not.toContain('preview')
  })

  it('shows the loading and error states', async () => {
    state.isPending = true
    let wrapper = await mountView()
    expect(wrapper.text()).toContain('Loading releases')

    state.isPending = false
    state.isError = true
    wrapper = await mountView()
    expect(wrapper.text()).toContain("Couldn't load the release calendar")
  })

  describe('month navigation', () => {
    const sets = [{ released_at: '1993-08-05' }, { released_at: '2026-09-25' }]

    // These windows are mostly empty; they pin the window, not the hiding, so show every month.
    beforeEach(showEmptyMonths)

    function stepper(wrapper: Awaited<ReturnType<typeof mountView>>, which: 'older' | 'newer') {
      return wrapper.findAll(`[data-test="release-${which}"]`)
    }

    it('asks for the default window without a param, unchanged from before', async () => {
      state.sets = sets
      state.calendar = { from: '2026-08-01', to: '2027-02-28', sets: [], secret_lair_drops: [] }
      const wrapper = await mountView()

      expect(state.window?.value).toEqual({ from: '2026-08-01', to: '2027-02-28' })
      // Newest bound reached; older open. Both the top and the bottom pair agree.
      expect(stepper(wrapper, 'newer').map((b) => b.attributes('disabled'))).toEqual(['', ''])
      expect(stepper(wrapper, 'older').map((b) => b.attributes('disabled'))).toEqual([
        undefined,
        undefined,
      ])
      expect(wrapper.find('[data-test="release-reset"]').exists()).toBe(false)
      // Seven month sections, newest first.
      expect(wrapper.findAll('section')).toHaveLength(7)
      expect(wrapper.findAll('section')[0]!.attributes('id')).toBe('releases-2027-02')
    })

    it('windows on ?month= and pages a whole window with Older / Newer', async () => {
      state.sets = sets
      state.calendar = { from: '2009-11-01', to: '2010-05-31', sets: [], secret_lair_drops: [] }
      const wrapper = await mountView('/releases/mtg?month=2010-05')

      expect(state.window?.value).toEqual({ from: '2009-11-01', to: '2010-05-31' })
      expect(wrapper.get('[data-test="release-range"]').text()).toMatch(/2009.*2010/)
      expect(wrapper.find('[data-test="release-reset"]').exists()).toBe(true)

      await stepper(wrapper, 'older')[0]!.trigger('click')
      await flushPromises()
      expect(router.currentRoute.value.query.month).toBe('2009-10')
      expect(state.window?.value).toEqual({ from: '2009-04-01', to: '2009-10-31' })

      await stepper(wrapper, 'newer')[1]!.trigger('click')
      await flushPromises()
      expect(router.currentRoute.value.query.month).toBe('2010-05')

      // Back to the default window drops the param altogether.
      await wrapper.get('[data-test="release-reset"]').trigger('click')
      await flushPromises()
      expect(router.currentRoute.value.query.month).toBeUndefined()
      expect(state.window?.value).toEqual({ from: '2026-08-01', to: '2027-02-28' })
    })

    it('closes Older at the first set and leaves out the months before it', async () => {
      state.sets = sets
      state.calendar = {
        from: '1993-02-01',
        to: '1993-08-31',
        sets: [
          {
            set: calendarSet('lea', 'Limited Edition Alpha', '1993-08-05'),
            released_at: '1993-08-05',
            secret_lair: false,
            precons: [],
            products: [],
          },
        ],
        secret_lair_drops: [],
      }
      const wrapper = await mountView('/releases/mtg?month=1993-08')

      expect(state.window?.value).toEqual({ from: '1993-02-01', to: '1993-08-31' })
      expect(stepper(wrapper, 'older').map((b) => b.attributes('disabled'))).toEqual(['', ''])
      expect(stepper(wrapper, 'newer')[0]!.attributes('disabled')).toBeUndefined()
      expect(wrapper.findAll('section')).toHaveLength(1)
      expect(wrapper.get('section').text()).toContain('Limited Edition Alpha')
    })

    it('clamps an out-of-range param and ignores a malformed one', async () => {
      state.sets = sets
      state.calendar = { from: '1993-02-01', to: '1993-08-31', sets: [], secret_lair_drops: [] }
      await mountView('/releases/mtg?month=1901-01')
      expect(state.window?.value).toEqual({ from: '1993-02-01', to: '1993-08-31' })

      await mountView('/releases/mtg?month=not-a-month')
      expect(state.window?.value).toEqual({ from: '2026-08-01', to: '2027-02-28' })
    })

    it('still renders while the set list (the bounds) loads, with no jump picker yet', async () => {
      state.sets = undefined
      state.calendar = { from: '2026-08-01', to: '2027-02-28', sets: [], secret_lair_drops: [] }
      const wrapper = await mountView()
      expect(wrapper.findAll('section')).toHaveLength(7)
      expect(wrapper.find('[data-test="release-year"]').exists()).toBe(false)
      // The default window can't move, so it's fetched at once, without waiting for the sets.
      expect(state.enabled?.value).toBe(true)
      expect(state.window?.value).toEqual({ from: '2026-08-01', to: '2027-02-28' })
    })

    it('holds a ?month= deep link until the set list settles, then asks once', async () => {
      state.sets = undefined
      state.calendar = { from: '2027-03-01', to: '2027-09-30', sets: [], secret_lair_drops: [] }
      // Later than the default top (2027-02), reachable because a set is listed further out.
      const wrapper = await mountView('/releases/mtg?month=2027-09')

      expect(state.enabled?.value).toBe(false)
      expect(wrapper.text()).toContain('Loading releases')
      expect(wrapper.text()).not.toContain("Couldn't load")
      expect(wrapper.find('section').exists()).toBe(false)
      // The deliberate loading-bounds behaviour: Older open, no jump picker yet.
      expect(stepper(wrapper, 'older')[0]!.attributes('disabled')).toBeUndefined()
      expect(wrapper.find('[data-test="release-year"]').exists()).toBe(false)

      state.setsQuery!.data.value = { data: [...sets, { released_at: '2027-11-14' }] }
      state.setsQuery!.isPending.value = false
      await flushPromises()
      expect(state.enabled?.value).toBe(true)
      // Not pulled down to the default top: the first request is the window asked for.
      expect(state.window?.value).toEqual({ from: '2027-03-01', to: '2027-09-30' })
      expect(wrapper.findAll('section')).toHaveLength(7)
    })

    it('clamps a far-past deep link before its first request', async () => {
      state.sets = undefined
      await mountView('/releases/mtg?month=1901-01')
      expect(state.enabled?.value).toBe(false)

      state.setsQuery!.data.value = { data: sets }
      state.setsQuery!.isPending.value = false
      await flushPromises()
      expect(state.enabled?.value).toBe(true)
      expect(state.window?.value).toEqual({ from: '1993-02-01', to: '1993-08-31' })
    })

    it('uses the param as given once the set list fails (the bounds stay unknown)', async () => {
      state.sets = undefined
      await mountView('/releases/mtg?month=2099-12')
      expect(state.enabled?.value).toBe(false)

      state.setsQuery!.isPending.value = false
      await flushPromises()
      expect(state.enabled?.value).toBe(true)
      expect(state.window?.value).toEqual({ from: '2099-06-01', to: '2099-12-31' })
    })

    it('jumps with the year and month pickers, the chosen month on top', async () => {
      state.sets = sets
      state.calendar = { from: '2026-08-01', to: '2027-02-28', sets: [], secret_lair_drops: [] }
      const wrapper = await mountView()

      const [yearSelect, monthSelect] = wrapper.findAllComponents(Select)
      // A new year keeps the month the reader is on (February).
      yearSelect!.vm.$emit('update:modelValue', '2004')
      await flushPromises()
      expect(router.currentRoute.value.query.month).toBe('2004-02')
      expect(state.window?.value).toEqual({ from: '2003-08-01', to: '2004-02-29' })

      monthSelect!.vm.$emit('update:modelValue', '2004-11')
      await flushPromises()
      expect(router.currentRoute.value.query.month).toBe('2004-11')
      expect(state.window?.value.to).toBe('2004-11-30')
    })
    it('keeps keyboard focus in the navigator when the pressed control goes away', async () => {
      state.sets = sets
      state.calendar = { from: '2009-11-01', to: '2010-05-31', sets: [], secret_lair_drops: [] }
      const wrapper = await mountView('/releases/mtg?month=2010-05', { attach: true })
      const range = wrapper.get('[data-test="release-range"]').element

      // A top step that stays enabled keeps focus, so Older can be pressed again.
      const topOlder = stepper(wrapper, 'older')[0]!.element as HTMLButtonElement
      topOlder.focus()
      await stepper(wrapper, 'older')[0]!.trigger('click')
      await flushPromises()
      expect(document.activeElement).toBe(topOlder)

      // The reset hides itself once it has done its job.
      ;(wrapper.get('[data-test="release-reset"]').element as HTMLElement).focus()
      await wrapper.get('[data-test="release-reset"]').trigger('click')
      await flushPromises()
      expect(router.currentRoute.value.query.month).toBeUndefined()
      expect(document.activeElement).toBe(range)

      // The bottom stepper unmounts while the new window loads.
      router.afterEach(() => {
        state.pending!.value = true
      })
      const bottomOlder = stepper(wrapper, 'older')[1]!
      ;(bottomOlder.element as HTMLElement).focus()
      await bottomOlder.trigger('click')
      await flushPromises()
      expect(wrapper.text()).toContain('Loading releases')
      expect(stepper(wrapper, 'older')).toHaveLength(1)
      expect(document.activeElement).toBe(range)
    })

    it('gives each month chip an accessible name that starts with what it shows', async () => {
      state.sets = sets
      state.calendar = { from: '2026-08-01', to: '2027-02-28', sets: [], secret_lair_drops: [] }
      const wrapper = await mountView()
      const chips = wrapper.findAll('nav[aria-label="Release calendar months"] li a')
      expect(chips).toHaveLength(7)
      for (const chip of chips) {
        // What a sighted reader sees: the month, then (a flex gap apart) the count.
        const visible = chip
          .findAll('span')
          .map((span) => span.text())
          .join(' ')
        expect(chip.attributes('aria-label')!.startsWith(visible)).toBe(true)
      }
      const current = chips.find((chip) => chip.attributes('aria-current') === 'date')!
      expect(current.attributes('aria-label')).toMatch(/^\S+ 2026 0 releases, this month$/)
    })
  })

  describe('type filter', () => {
    const sets = [{ released_at: '1993-08-05' }, { released_at: '2026-09-25' }]

    function release(code: string, name: string, released_at: string, set_type: string) {
      return {
        set: { ...calendarSet(code, name, released_at), set_type },
        released_at,
        secret_lair: false,
        precons: [],
        products: [],
      }
    }

    // A November 2023 window: an expansion and a Secret Lair drop in November, a commander set
    // in October, and nothing at all in the months before.
    function busyWindow(): ReleaseCalendar {
      return {
        from: '2023-05-01',
        to: '2023-11-30',
        sets: [
          release('woc', 'Wilds of Eldraine Commander', '2023-10-06', 'commander'),
          release('lci', 'The Lost Caverns of Ixalan', '2023-11-17', 'expansion'),
        ],
        secret_lair_drops: [
          {
            slug: 'tomb',
            title: 'Tomb Raider',
            set_code: 'sld',
            released_at: '2023-11-03',
            products: [],
            sale: null,
            sale_time_unknown: false,
          },
        ],
      }
    }

    function typeToggle(wrapper: VueWrapper, key: string) {
      return wrapper.get(`[data-test="release-type"][data-type="${key}"]`)
    }

    function chipCounts(wrapper: VueWrapper) {
      return wrapper
        .findAll('nav[aria-label="Release calendar months"] li a')
        .slice(0, 2)
        .map((chip) => chip.findAll('span')[1]!.text())
    }

    it('offers every type, unpressed, with the window unfiltered', async () => {
      state.sets = sets
      state.calendar = busyWindow()
      const wrapper = await mountView('/releases/mtg?month=2023-11')

      const group = wrapper.get('[role="group"][aria-labelledby="release-type-label"]')
      expect(wrapper.get('#release-type-label').text()).toBe('Type')
      const toggles = group.findAll('[data-test="release-type"]')
      expect(toggles.map((t) => t.attributes('data-type'))).toEqual([
        'core',
        'expansion',
        'commander',
        'draft_innovation',
        'masters',
        'funny',
        'box',
        'secret_lair',
      ])
      expect(toggles.every((t) => t.attributes('aria-pressed') === 'false')).toBe(true)
      expect(typeToggle(wrapper, 'secret_lair').attributes('aria-label')).toBe(
        'Secret Lair 1 release in these months',
      )
      expect(wrapper.find('[data-test="release-type-clear"]').exists()).toBe(false)
      expect(wrapper.get('[data-test="release-summary"]').text()).toBe('3 releases')
    })

    it('filters what renders from ?type=, counts included', async () => {
      state.sets = sets
      state.calendar = busyWindow()
      showEmptyMonths()
      const wrapper = await mountView('/releases/mtg?month=2023-11&type=secret_lair')

      expect(typeToggle(wrapper, 'secret_lair').attributes('aria-pressed')).toBe('true')
      // An unselected type's count is the whole window's, its releases hidden — so its name
      // says "in these months", never "in view".
      expect(typeToggle(wrapper, 'expansion').attributes('aria-label')).toMatch(
        /^Expansion [1-9]\d* releases? in these months$/,
      )
      const [november, october, september] = wrapper.findAll('section')
      expect(november!.find('[data-group="sets"]').exists()).toBe(false)
      expect(november!.get('[data-group="secret-lair"]').text()).toContain('Tomb Raider')
      expect(november!.text()).not.toContain('Lost Caverns')
      expect(november!.text()).toContain('1 Secret Lair')
      // October had a release, just not a matching one; September had nothing at all.
      expect(october!.text()).toContain('No matching releases this month.')
      expect(october!.text()).not.toContain('Wilds of Eldraine')
      expect(september!.text()).toContain('Nothing in the catalog for this month yet.')
      // The header and the month chips follow the filter, and say so.
      expect(wrapper.get('[data-test="release-summary"]').text()).toBe(
        '1 of 3 releases matches the type filter',
      )
      expect(chipCounts(wrapper)).toEqual(['1', '0'])
      const chip = wrapper.find('nav[aria-label="Release calendar months"] li a')
      expect(chip.attributes('aria-label')).toMatch(/1 matching release$/)
      // The request is the same window either way: the filter is client-side.
      expect(state.window?.value).toEqual({ from: '2023-05-01', to: '2023-11-30' })
    })

    it('ignores an unknown or malformed value', async () => {
      state.sets = sets
      state.calendar = busyWindow()
      const wrapper = await mountView('/releases/mtg?month=2023-11&type=bogus,<x>')
      expect(wrapper.findAll('article')).toHaveLength(3)
      expect(wrapper.get('[data-test="release-summary"]').text()).toBe('3 releases')
      expect(wrapper.find('[data-test="release-type"][aria-pressed="true"]').exists()).toBe(false)
    })

    it('toggles into the route (keeping ?month=), replacing rather than pushing', async () => {
      state.sets = sets
      state.calendar = busyWindow()
      const wrapper = await mountView('/releases/mtg?month=2023-11')
      const replace = vi.spyOn(router, 'replace')
      const push = vi.spyOn(router, 'push')

      await typeToggle(wrapper, 'expansion').trigger('click')
      await flushPromises()
      expect(router.currentRoute.value.query).toEqual({ month: '2023-11', type: 'expansion' })
      await typeToggle(wrapper, 'secret_lair').trigger('click')
      await flushPromises()
      expect(router.currentRoute.value.query.type).toBe('expansion,secret_lair')
      expect(replace).toHaveBeenCalledTimes(2)
      expect(push).not.toHaveBeenCalled()
      expect(wrapper.findAll('article')).toHaveLength(2)
      // October's commander set is filtered out, so October (empty) goes, chip and all.
      expect(chipCounts(wrapper)).toEqual(['2'])

      // Untoggling the last type drops the param altogether.
      await typeToggle(wrapper, 'expansion').trigger('click')
      await flushPromises()
      await typeToggle(wrapper, 'secret_lair').trigger('click')
      await flushPromises()
      expect(router.currentRoute.value.query).toEqual({ month: '2023-11' })
      expect(wrapper.findAll('article')).toHaveLength(3)
    })

    it('keeps ?type= through Older, Newer, a jump and the Upcoming reset', async () => {
      state.sets = sets
      state.calendar = busyWindow()
      const wrapper = await mountView('/releases/mtg?month=2023-11&type=commander')

      await wrapper.findAll('[data-test="release-older"]')[0]!.trigger('click')
      await flushPromises()
      expect(router.currentRoute.value.query).toEqual({ month: '2023-04', type: 'commander' })
      await wrapper.findAll('[data-test="release-newer"]')[0]!.trigger('click')
      await flushPromises()
      expect(router.currentRoute.value.query).toEqual({ month: '2023-11', type: 'commander' })
      wrapper.findAllComponents(Select)[0]!.vm.$emit('update:modelValue', '2010')
      await flushPromises()
      expect(router.currentRoute.value.query).toEqual({ month: '2010-11', type: 'commander' })
      // The reset returns the window to "what's coming"; the filter is the reader's own.
      await wrapper.get('[data-test="release-reset"]').trigger('click')
      await flushPromises()
      expect(router.currentRoute.value.query).toEqual({ type: 'commander' })
      expect(typeToggle(wrapper, 'commander').attributes('aria-pressed')).toBe('true')
    })

    it('clears the filter and keeps focus in the row', async () => {
      state.sets = sets
      state.calendar = busyWindow()
      const wrapper = await mountView('/releases/mtg?month=2023-11&type=expansion,commander', {
        attach: true,
      })
      expect(wrapper.findAll('article')).toHaveLength(2)

      const clear = wrapper.get('[data-test="release-type-clear"]')
      expect(clear.text()).toBe('Clear')
      ;(clear.element as HTMLElement).focus()
      await clear.trigger('click')
      await flushPromises()
      expect(router.currentRoute.value.query).toEqual({ month: '2023-11' })
      expect(wrapper.findAll('article')).toHaveLength(3)
      expect(wrapper.find('[data-test="release-type-clear"]').exists()).toBe(false)
      expect(document.activeElement).toBe(typeToggle(wrapper, 'core').element)
    })
  })

  describe('hide empty months', () => {
    const sets = [{ released_at: '1993-08-05' }, { released_at: '2026-09-25' }]
    const NAV = 'nav[aria-label="Release calendar months"]'

    // November 2023: an expansion and a commander set in November, a Secret Lair drop in
    // October, and nothing in the five months before.
    function window2023(): ReleaseCalendar {
      const set = (code: string, name: string, released_at: string, set_type: string) => ({
        set: { ...calendarSet(code, name, released_at), set_type },
        released_at,
        secret_lair: false,
        precons: [],
        products: [],
      })
      return {
        from: '2023-05-01',
        to: '2023-11-30',
        sets: [
          set('lci', 'The Lost Caverns of Ixalan', '2023-11-17', 'expansion'),
          set('lcc', 'Lost Caverns Commander', '2023-11-17', 'commander'),
        ],
        secret_lair_drops: [
          {
            slug: 'tomb',
            title: 'Tomb Raider',
            set_code: 'sld',
            released_at: '2023-10-03',
            products: [],
            sale: null,
            sale_time_unknown: false,
          },
        ],
      }
    }

    function sectionIds(wrapper: VueWrapper) {
      return wrapper.findAll('section').map((section) => section.attributes('id'))
    }
    function chipHrefs(wrapper: VueWrapper) {
      return wrapper.findAll(`${NAV} li a`).map((chip) => chip.attributes('href'))
    }

    it('hides the empty months and their chips by default, and says how many', async () => {
      state.sets = sets
      state.calendar = window2023()
      const wrapper = await mountView('/releases/mtg?month=2023-11')

      expect(sectionIds(wrapper)).toEqual(['releases-2023-11', 'releases-2023-10'])
      expect(chipHrefs(wrapper)).toEqual(['#releases-2023-11', '#releases-2023-10'])
      expect(wrapper.text()).not.toContain('Nothing in the catalog for this month yet.')

      const toggle = wrapper.get('[data-test="release-hide-empty"]')
      expect(toggle.element.tagName).toBe('BUTTON')
      expect(toggle.text()).toBe('Hide empty months')
      expect(toggle.attributes('aria-pressed')).toBe('true')
      const count = wrapper.get('[data-test="release-hidden-count"]')
      expect(count.text()).toBe('5 hidden')
      expect(toggle.attributes('aria-describedby')).toBe(count.attributes('id'))

      // The header counts, the range label and the request are the whole window's.
      expect(wrapper.get('[data-test="release-summary"]').text()).toBe('3 releases')
      expect(wrapper.get('[data-test="release-range"]').text()).toMatch(/May 2023.*November 2023/)
      expect(state.window?.value).toEqual({ from: '2023-05-01', to: '2023-11-30' })
    })

    it('shows them again when toggled off, and remembers the choice', async () => {
      state.sets = sets
      state.calendar = window2023()
      const wrapper = await mountView('/releases/mtg?month=2023-11')
      const replace = vi.spyOn(router, 'replace')
      const push = vi.spyOn(router, 'push')

      await wrapper.get('[data-test="release-hide-empty"]').trigger('click')
      await flushPromises()
      expect(sectionIds(wrapper)).toHaveLength(7)
      expect(chipHrefs(wrapper)).toHaveLength(7)
      expect(wrapper.findAll('section')[2]!.text()).toContain(
        'Nothing in the catalog for this month yet.',
      )
      expect(wrapper.get('[data-test="release-hide-empty"]').attributes('aria-pressed')).toBe(
        'false',
      )
      expect(wrapper.find('[data-test="release-hidden-count"]').exists()).toBe(false)
      expect(localStorage.getItem(HIDE_EMPTY_KEY)).toBe('0')
      // A display preference: neither the route nor the request moves.
      expect(replace).not.toHaveBeenCalled()
      expect(push).not.toHaveBeenCalled()
      expect(router.currentRoute.value.query).toEqual({ month: '2023-11' })
      expect(state.window?.value).toEqual({ from: '2023-05-01', to: '2023-11-30' })

      // A returning reader gets the stored choice.
      const again = await mountView('/releases/mtg?month=2023-11')
      expect(again.findAll('section')).toHaveLength(7)
    })

    it('hides a month the type filter emptied', async () => {
      state.sets = sets
      state.calendar = window2023()
      const wrapper = await mountView('/releases/mtg?month=2023-11&type=secret_lair')

      expect(sectionIds(wrapper)).toEqual(['releases-2023-10'])
      expect(chipHrefs(wrapper)).toEqual(['#releases-2023-10'])
      expect(wrapper.text()).not.toContain('No matching releases this month.')
      expect(wrapper.get('[data-test="release-hidden-count"]').text()).toBe('6 hidden')
      expect(wrapper.get('[data-test="release-summary"]').text()).toBe(
        '1 of 3 releases matches the type filter',
      )
    })

    it('says so when every month is hidden, and offers to show them', async () => {
      state.sets = sets
      state.calendar = { from: '2009-11-01', to: '2010-05-31', sets: [], secret_lair_drops: [] }
      const wrapper = await mountView('/releases/mtg?month=2010-05', { attach: true })

      expect(wrapper.findAll('section')).toHaveLength(0)
      const empty = wrapper.get('[data-test="release-all-hidden"]')
      expect(empty.text()).toContain('No releases in these months.')
      // The navigator keeps the toggle (and its count), with no chip row left behind it.
      expect(wrapper.get('[data-test="release-hide-empty"]').attributes('aria-pressed')).toBe(
        'true',
      )
      expect(wrapper.get('[data-test="release-hidden-count"]').text()).toBe('7 hidden')
      expect(wrapper.find(`${NAV} ul`).exists()).toBe(false)
      expect(wrapper.get(NAV).text()).not.toContain('Months')
      // The bottom stepper stays.
      expect(wrapper.findAll('[data-test="release-older"]')).toHaveLength(2)

      await wrapper.get('[data-test="release-show-empty"]').trigger('click')
      await flushPromises()
      expect(wrapper.find('[data-test="release-all-hidden"]').exists()).toBe(false)
      expect(wrapper.findAll('section')).toHaveLength(7)
      expect(localStorage.getItem(HIDE_EMPTY_KEY)).toBe('0')
      expect(document.activeElement).toBe(wrapper.get('#releases-2010-05').element)
    })

    it('words the all-hidden state for a type filter', async () => {
      state.sets = sets
      state.calendar = window2023()
      const wrapper = await mountView('/releases/mtg?month=2023-11&type=masters')

      expect(wrapper.findAll('section')).toHaveLength(0)
      expect(wrapper.get('[data-test="release-all-hidden"]').text()).toContain(
        'No matching releases in these months.',
      )
      expect(wrapper.get('[data-test="release-hidden-count"]').text()).toBe('7 hidden')
    })

    it('shows no toggle until the window loads', async () => {
      state.sets = sets
      state.isPending = true
      const wrapper = await mountView()
      expect(wrapper.find('[data-test="release-hide-empty"]').exists()).toBe(false)
    })
  })
})

describe('ReleaseCalendarView Secret Lair sales', () => {
  // A superdrop Monday (two drops, one sale), a set the same day, an unscheduled Friday drop and
  // a single-drop sale a week later: one countdown block per sale, none for the rest.
  const sale7 = { queue_opens_at: '2026-12-07T16:00:00Z', starts_at: '2026-12-07T17:00:00Z' }
  const sale14 = { queue_opens_at: '2026-12-14T16:00:00Z', starts_at: '2026-12-14T17:00:00Z' }
  const drop = (
    slug: string,
    released_at: string,
    sale: typeof sale7 | null,
    sale_time_unknown = false,
  ) => ({
    slug,
    title: `Drop ${slug}`,
    set_code: 'sld',
    released_at,
    products: [] as Product[],
    sale,
    sale_time_unknown,
  })

  // The sale blocks, not the type filter's own `role="group"` row.
  const SALE_GROUP = '[role="group"][aria-label^="Secret Lair sale"]'

  beforeEach(() => {
    vi.useFakeTimers()
    // The queue hour of the first sale.
    vi.setSystemTime(new Date('2026-12-07T16:47:55Z'))
    state.isPending = false
    state.isError = false
    state.sets = undefined
    state.setsQuery = undefined
    state.window = undefined
    state.enabled = undefined
    state.pending = undefined
    localStorage.clear()
    state.calendar = {
      from: '2026-12-01',
      to: '2026-12-31',
      sets: [
        {
          set: calendarSet('xyz', 'Monday Set', '2026-12-07'),
          released_at: '2026-12-07',
          secret_lair: false,
          precons: [],
          products: [],
        },
      ],
      secret_lair_drops: [
        drop('super-a', '2026-12-07', sale7),
        drop('super-b', '2026-12-07', sale7),
        drop('con', '2026-12-11', null, true),
        drop('next', '2026-12-14', sale14),
      ],
    }
  })
  afterEach(() => {
    // `enableAutoUnmount` unmounts what these tests mounted.
    mounted = []
    vi.useRealTimers()
  })

  it('renders one countdown block per sale instant, with the drop count', async () => {
    const wrapper = await mountView()
    const groups = wrapper.findAll(SALE_GROUP)
    expect(groups).toHaveLength(2)
    expect(wrapper.findAll('[role="timer"]')).toHaveLength(2)

    // Latest first: next week's sale, then the superdrop — one block covering both drops, in
    // the queue hour.
    const [next, superdrop] = groups
    expect(superdrop!.text()).toContain('Secret Lair sale · 2 drops')
    expect(superdrop!.text()).toContain('Queue open')
    expect(superdrop!.get('[role="timer"]').text()).toBe('12m 05s')
    expect(superdrop!.findAll('time').map((t) => t.attributes('datetime'))).toEqual([
      sale7.queue_opens_at,
      sale7.starts_at,
    ])
    expect(superdrop!.text()).toContain('Drop super-a')
    expect(superdrop!.text()).toContain('Drop super-b')
    // The set and the unscheduled drop stand outside any group.
    expect(superdrop!.text()).not.toContain('Monday Set')
    expect(wrapper.text()).toContain('Monday Set')
    expect(groups.some((g) => g.text().includes('Drop con'))).toBe(false)

    expect(next!.text()).toContain('Secret Lair sale · 1 drop')
    expect(next!.text()).toContain('Queue opens in')
    expect(next!.text()).toContain('Drop next')
    // Unmounting releases the shared clock (it is module-level, so a leak would outlive the test).
    wrapper.unmount()
    expect(vi.getTimerCount()).toBe(0)
  })

  it('dissolves a group at its sale start, flipping its chips, and stops the clock last', async () => {
    const wrapper = await mountView()
    // Before the start the superdrop's rows are still due, though it's past local midnight.
    const superRow = () =>
      wrapper.findAll('article').find((a) => a.text().includes('Drop super-a'))!
    expect(superRow().text()).toContain('Releases')
    // The header counts the two pending superdrop rows, the Friday drop and next week's.
    expect(wrapper.text()).toMatch(/5 releases\s*·\s*4 upcoming/)
    vi.setSystemTime(new Date('2026-12-07T17:00:00Z'))
    vi.advanceTimersByTime(1000)
    await flushPromises()

    const groups = wrapper.findAll(SALE_GROUP)
    expect(groups).toHaveLength(1)
    expect(groups[0]!.text()).toContain('Drop next')
    // The header moves with the chips: the started superdrop is no longer upcoming.
    expect(wrapper.text()).toMatch(/5 releases\s*·\s*2 upcoming/)
    // The superdrop's rows remain, now released.
    expect(superRow().text()).toContain('Released')
    expect(superRow().text()).not.toContain('Releases')
    expect(vi.getTimerCount()).toBe(1)
    wrapper.unmount()
    expect(vi.getTimerCount()).toBe(0)
  })

  it('says only an upcoming unscheduled drop has an unknown sale time', async () => {
    state.calendar!.secret_lair_drops.push(
      drop('old-con', '2026-12-04', null, true),
      // A straggler listing: no sale, but not unknown — that sale already happened.
      drop('straggler', '2026-12-21', null),
    )
    const wrapper = await mountView()
    const row = (title: string) => wrapper.findAll('article').find((a) => a.text().includes(title))!
    expect(row('Drop con').text()).toContain(SALE_TIME_UNKNOWN_NOTE)
    expect(row('Drop old-con').text()).not.toContain('Sale time')
    expect(row('Drop straggler').text()).not.toContain('Sale time')
    expect(row('Drop super-a').text()).not.toContain('Sale time')
    expect(row('Drop next').text()).not.toContain('Sale time')
    expect(wrapper.text()).not.toMatch(/no (sale|queue)/i)
  })

  it('gives a drop dated on a confirmed off-Monday sale day its countdown', async () => {
    // The Wednesday Doomsdrop (issue #750): three drops, one sale, one countdown.
    const sale16 = { queue_opens_at: '2026-12-16T16:00:00Z', starts_at: '2026-12-16T17:00:00Z' }
    state.calendar = {
      from: '2026-12-01',
      to: '2026-12-31',
      sets: [],
      secret_lair_drops: [
        drop('bound-by-fate', '2026-12-16', sale16),
        drop('squirrel-girl', '2026-12-16', sale16),
        drop('will-of-doom', '2026-12-16', sale16),
      ],
    }
    const wrapper = await mountView()
    const groups = wrapper.findAll(SALE_GROUP)
    expect(groups).toHaveLength(1)
    expect(groups[0]!.text()).toContain('Secret Lair sale · 3 drops')
    expect(groups[0]!.findAll('time').map((t) => t.attributes('datetime'))).toEqual([
      sale16.queue_opens_at,
      sale16.starts_at,
    ])
    expect(wrapper.findAll('[role="timer"]')).toHaveLength(1)
    expect(wrapper.text()).not.toContain('Sale time')
  })

  it("renders a sale group inside its month's Secret Lair group, and follows ?type=", async () => {
    let wrapper = await mountView()
    const [december] = wrapper.findAll('section')
    expect(december!.attributes('id')).toBe('releases-2026-12')
    // Counts are per drop: four Secret Lair drops though two of them share one block.
    expect(december!.text()).toContain('1 set · 4 Secret Lair')
    const sets = december!.get('[data-group="sets"]')
    const lair = december!.get('[data-group="secret-lair"]')
    expect(sets.findAll(SALE_GROUP)).toHaveLength(0)
    expect(sets.text()).toContain('Monday Set')
    expect(lair.text()).toMatch(/Secret Lair\s*· 4/)
    // In the group, newest first: next week's block, the lone Friday drop, the superdrop block.
    const lairRows = lair
      .findAll(`${SALE_GROUP}, :scope > article`)
      .map((el) => (el.attributes('role') === 'group' ? el.attributes('aria-label') : el.text()))
    expect(lairRows).toHaveLength(3)
    expect(lairRows[0]).toBe('Secret Lair sale, 1 drop')
    expect(lairRows[1]).toContain('Drop con')
    expect(lairRows[2]).toBe('Secret Lair sale, 2 drops')
    wrapper.unmount()

    // Filtered to Secret Lair: the blocks stay, the set goes.
    wrapper = await mountView('/releases/mtg?type=secret_lair')
    expect(wrapper.findAll(SALE_GROUP)).toHaveLength(2)
    expect(wrapper.find('[data-group="sets"]').exists()).toBe(false)
    expect(wrapper.text()).not.toContain('Monday Set')
    expect(wrapper.get('[data-test="release-summary"]').text()).toMatch(
      /4 of 5 releases match the type filter\s*·\s*4 upcoming/,
    )
    wrapper.unmount()

    // Filtered to expansions: no block, no countdown, the set alone.
    wrapper = await mountView('/releases/mtg?type=expansion')
    expect(wrapper.findAll(SALE_GROUP)).toHaveLength(0)
    expect(wrapper.find('[role="timer"]').exists()).toBe(false)
    expect(wrapper.find('[data-group="secret-lair"]').exists()).toBe(false)
    expect(wrapper.text()).toContain('Monday Set')
  })
})
