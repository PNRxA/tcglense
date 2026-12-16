import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { enableAutoUnmount, flushPromises, mount } from '@vue/test-utils'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { createMemoryHistory, createRouter } from 'vue-router'
import { createPinia } from 'pinia'
import { toValue, type Component } from 'vue'
import type {
  AlmanacColorPie,
  AlmanacMethod,
  AlmanacRecords,
  AlmanacTimeline,
  AlmanacYear,
  Card,
} from '@/lib/api'

// The three catalog-statistics pages, mounted over a real query client and router with the
// almanac fetchers mocked at the `@/lib/api` seam — so the composables, the 404 → soft-404
// path and the pure view models are the real ones.
const api = vi.hoisted(() => ({
  getAlmanacTimeline: vi.fn<typeof import('@/lib/api').getAlmanacTimeline>(),
  getAlmanacRecords: vi.fn<typeof import('@/lib/api').getAlmanacRecords>(),
  getAlmanacColorPie: vi.fn<typeof import('@/lib/api').getAlmanacColorPie>(),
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
import StatsColorPieView from '@/views/StatsColorPieView.vue'
import StatsRecordsView from '@/views/StatsRecordsView.vue'
import StatsTimelineView from '@/views/StatsTimelineView.vue'

enableAutoUnmount(afterEach)

const noColors = { white: 0, blue: 0, black: 0, red: 0, green: 0, multicolor: 0, colorless: 0 }
const method: AlmanacMethod = {
  as_of: '2026-12-16',
  excluded_layouts: ['token'],
  excluded_set_types: [],
  design_excluded_set_types: ['funny'],
  excluded: {
    folded_variants: 0,
    digital: 0,
    non_english: 0,
    layout: 5,
    set_type: 0,
    undated: 0,
    future: 0,
  },
  printings: 106,
  cards: 105,
}

function year(y: number, overrides: Partial<AlmanacYear> = {}): AlmanacYear {
  return {
    year: y,
    printings: 95,
    new_printings: 94,
    reprint_printings: 1,
    new_cards: 94,
    lands: 0,
    avg_mana_value: 3.47,
    colors: { ...noColors, white: 22, blue: 18 },
    creatures_averaged: 23,
    avg_power: 2.65,
    avg_toughness: 2.96,
    avg_rules_text_chars: 33.5,
    avg_keywords: 0.41,
    top_keywords: [],
    sets_released: 2,
    sets_by_type: [{ set_type: 'expansion', sets: 2 }],
    ...overrides,
  }
}

const timeline: AlmanacTimeline = {
  method,
  partial_year: 2026,
  years: [year(2024), year(2026, { new_cards: 11 })],
  keyword_trends: [
    {
      keyword: 'Vigilance',
      cards: 15,
      by_year: [
        { year: 2024, cards: 13 },
        { year: 2026, cards: 2 },
      ],
    },
    {
      keyword: 'Deathtouch',
      cards: 8,
      by_year: [
        { year: 2024, cards: 8 },
        { year: 2026, cards: 0 },
      ],
    },
  ],
}

const card = (id: string, name: string) =>
  ({ id, name, set_code: 'dmb', set_name: 'Dummy Base Set', has_image: false }) as Card

const records: AlmanacRecords = {
  method,
  records: [
    {
      key: 'longest_name',
      unit: 'characters',
      entries: [{ card: card('c1', 'Very Long Name'), value: 24, detail: null }],
    },
    {
      key: 'brand_new_record',
      unit: 'widgets',
      entries: [{ card: card('c2', 'Widget'), value: 3, detail: null }],
    },
  ],
  unavailable: ['most_rulings'],
}

const pie: AlmanacColorPie = {
  method,
  available: true,
  totals: { ...noColors, white: 20, blue: 10 },
  tags: [
    {
      slug: 'removal',
      label: 'removal',
      description: 'Kills things',
      cards: 4,
      counts: { ...noColors, white: 3, blue: 1 },
    },
  ],
  missing_tags: ['card-advantage'],
}

const Stub = { template: '<div />' }

async function mountView(view: Component, game = 'mtg') {
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [{ path: '/:any(.*)*', component: Stub }],
  })
  await router.push(`/stats/${game}`)
  await router.isReady()
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  const wrapper = mount(view, {
    props: { game },
    global: { plugins: [router, createPinia(), [VueQueryPlugin, { queryClient }]] },
  })
  await flushPromises()
  return wrapper
}

const lastMeta = () => vi.mocked(usePageMeta).mock.lastCall![0]!

beforeEach(() => {
  api.getAlmanacTimeline.mockResolvedValue(timeline)
  api.getAlmanacRecords.mockResolvedValue(records)
  api.getAlmanacColorPie.mockResolvedValue(pie)
})

describe('StatsTimelineView', () => {
  it('draws every chart with its takeaway, and flags the partial year', async () => {
    const wrapper = await mountView(StatsTimelineView)
    expect(api.getAlmanacTimeline).toHaveBeenCalledWith('mtg', expect.anything())
    expect(wrapper.find('h1').text()).toBe('Magic over time')
    const charts = wrapper.findAll('[data-chart]').map((c) => c.attributes('data-chart'))
    expect(charts).toContain('printings')
    expect(charts).toContain('keyword-trends')
    expect(wrapper.text()).toContain('2026 is still under way')
    expect(wrapper.text()).toContain('2024 printed the most: 95 printings.')
    // The partial year is marked on the axis and in each table.
    expect(wrapper.find('[data-chart="printings"]').text()).toContain('2026 so far')
    expect(wrapper.find('[data-chart="printings"] table').text()).toContain('2026 (so far)')
    // A gap year (2025) keeps its slot on the axis but no table row.
    expect(wrapper.find('[data-chart="printings"] table').text()).not.toContain('2025')
    expect(wrapper.text()).toContain('How this is counted')
    expect(toValue(lastMeta().canonicalPath)).toBe('/stats/mtg/timeline')
  })

  it('switches a keyword line off from its legend, keeping at least one on', async () => {
    const wrapper = await mountView(StatsTimelineView)
    const card = wrapper.find('[data-chart="keyword-trends"]')
    const buttons = card.findAll('button[aria-pressed]')
    expect(buttons.map((b) => b.text())).toEqual(['Vigilance', 'Deathtouch'])
    await buttons[0]!.trigger('click')
    expect(buttons[0]!.attributes('aria-pressed')).toBe('false')
    await buttons[1]!.trigger('click')
    expect(buttons[1]!.attributes('aria-pressed')).toBe('true')
  })

  it('treats a 404 as an unknown game: no charts, noindex, no canonical', async () => {
    api.getAlmanacTimeline.mockRejectedValue(new ApiError('not found', 404))
    const wrapper = await mountView(StatsTimelineView, 'zzz')
    expect(wrapper.text()).toContain("There's no game called “zzz”")
    expect(wrapper.find('[data-chart]').exists()).toBe(false)
    expect(toValue(lastMeta().noindex)).toBe(true)
    expect(toValue(lastMeta().canonicalPath)).toBeNull()
  })

  it('shows the shared empty panel, not blank charts, for a catalog with no dated cards', async () => {
    api.getAlmanacTimeline.mockResolvedValue({ ...timeline, years: [], partial_year: null })
    const wrapper = await mountView(StatsTimelineView)
    expect(wrapper.find('[data-test="timeline-empty"]').text()).toContain(
      'No dated cards in the catalog yet.',
    )
    expect(wrapper.find('[data-chart]').exists()).toBe(false)
    expect(wrapper.text()).toContain('How this is counted')
  })

  it('says so when the read fails for another reason', async () => {
    api.getAlmanacTimeline.mockRejectedValue(new ApiError('boom', 500))
    const wrapper = await mountView(StatsTimelineView)
    expect(wrapper.text()).toContain("Couldn't load the timeline")
    expect(toValue(lastMeta().noindex)).toBe(false)
  })
})

describe('StatsRecordsView', () => {
  it('links each holder to its card and words an unknown record key', async () => {
    const wrapper = await mountView(StatsRecordsView)
    const longest = wrapper.find('[data-record="longest_name"]')
    expect(longest.text()).toContain('Longest name')
    expect(longest.find('a').attributes('href')).toBe('/cards/mtg/cards/c1')
    expect(longest.text()).toContain('24 characters')
    expect(wrapper.find('[data-record="brand_new_record"]').text()).toContain('Brand new record')
  })

  it('names an unavailable record honestly rather than drawing zeros', async () => {
    const wrapper = await mountView(StatsRecordsView)
    const note = wrapper.find('[data-test="unavailable-records"]')
    expect(note.text()).toContain('Most rulings')
    expect(note.text()).toContain("rulings haven't been imported")
    expect(wrapper.find('[data-record="most_rulings"]').exists()).toBe(false)
  })

  it('shows the shared empty panel when there is nothing to rank', async () => {
    api.getAlmanacRecords.mockResolvedValue({ ...records, records: [] })
    const wrapper = await mountView(StatsRecordsView)
    expect(wrapper.find('[data-test="records-empty"]').text()).toContain('No records yet.')
    expect(wrapper.find('[data-record]').exists()).toBe(false)
    // An unavailable record is still named under the panel.
    expect(wrapper.find('[data-test="unavailable-records"]').exists()).toBe(true)
  })
})

describe('StatsColorPieView', () => {
  it('reads the grid both ways and links each function to its card search', async () => {
    const wrapper = await mountView(StatsColorPieView)
    const row = () => wrapper.find('tr[data-row="removal"]')
    expect(row().find('a').attributes('href')).toBe('/cards/mtg/cards?q=otag:removal')
    expect(row().findAll('td')[0]!.text()).toBe('75%')
    expect(row().findAll('td')[0]!.attributes('aria-label')).toBe(
      'Removal: 75% are white (3 of 4 cards)',
    )
    const toggle = wrapper.findAll('[aria-label="Colour pie reading"] button')
    await toggle[1]!.trigger('click')
    expect(row().findAll('td')[0]!.text()).toBe('15%')
    expect(row().findAll('td')[1]!.text()).toBe('10%')
    expect(wrapper.find('[data-test="missing-tags"]').text()).toContain('Card advantage')
  })

  it('says the tags are missing rather than drawing a grid of zeros', async () => {
    api.getAlmanacColorPie.mockResolvedValue({
      ...pie,
      available: false,
      tags: [],
      totals: noColors,
    })
    const wrapper = await mountView(StatsColorPieView)
    expect(wrapper.find('[data-test="pie-unavailable"]').text()).toContain(
      "Function tags haven't been imported",
    )
    expect(wrapper.find('table').exists()).toBe(false)
    expect(wrapper.find('[aria-label="Colour pie reading"]').exists()).toBe(false)
  })
})
