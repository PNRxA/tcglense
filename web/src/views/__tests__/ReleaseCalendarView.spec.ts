import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { defineComponent, type Ref } from 'vue'
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils'
import { createMemoryHistory, createRouter, type Router } from 'vue-router'
import type { CardSet, PreconDeck, Product, ReleaseCalendar, ReleaseWindow } from '@/lib/api'
import { RELEASE_HEADS_UP_PATH } from '@/lib/releases'
import { Select } from '@/components/ui/select'

// The month sections, the entries inside them and the links they carry are what the page is
// for; the calendar query is mocked at the composable seam so the test pins the rendering, not
// fetch — the window navigation (`useReleaseCalendarNav`) is the real one, over a mocked set
// list, so the param → window → request chain is exercised end to end.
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
    global: { plugins: [router] },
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
        },
      ],
    }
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

    // What the set ships, nested and linked.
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
})
