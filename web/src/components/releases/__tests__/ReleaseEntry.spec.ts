import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { defineComponent } from 'vue'
import { enableAutoUnmount, mount } from '@vue/test-utils'
import { createMemoryHistory, createRouter } from 'vue-router'
import ReleaseEntry from '@/components/releases/ReleaseEntry.vue'
import type {
  PreconDeck,
  Product,
  SecretLairDropRelease,
  SecretLairSale,
  SetRelease,
} from '@/lib/api'
import { SALE_TIME_UNKNOWN_NOTE, type CalendarEntry } from '@/lib/releases'

// A row carries no countdown and no clock of its own (drops sharing a sale share one block in
// `SaleGroup`); its chip's tense follows `tenseAt`, and a scheduled drop flips at its sale
// start rather than at local midnight.
enableAutoUnmount(afterEach)

const Stub = defineComponent({ template: '<div />' })
const router = createRouter({
  history: createMemoryHistory(),
  routes: [{ path: '/:any(.*)*', component: Stub }],
})

// A PST Monday: queue 8 a.m. PT (16:00Z), sale 9 a.m. PT (17:00Z).
const SALE: SecretLairSale = {
  queue_opens_at: '2026-12-07T16:00:00Z',
  starts_at: '2026-12-07T17:00:00Z',
}

function dropEntry(
  sale: SecretLairSale | null,
  date = '2026-12-07',
  sale_time_unknown = false,
): CalendarEntry {
  const release: SecretLairDropRelease = {
    slug: 'monday-drop',
    title: 'Monday Drop',
    set_code: 'sld',
    released_at: date,
    products: [],
    sale,
    sale_time_unknown,
  }
  return { kind: 'drop', key: 'drop:monday-drop', date, release }
}

function setEntry(precons: PreconDeck[], products: Product[]): CalendarEntry {
  const release: SetRelease = {
    set: {
      code: 'blb',
      name: 'Bloomburrow',
      set_type: 'expansion',
      released_at: '2026-12-11',
      card_count: 281,
      icon_svg_uri: null,
      parent_set_code: null,
      has_drops: false,
      drop_noun: null,
      has_subtypes: false,
    },
    released_at: '2026-12-11',
    secret_lair: false,
    precons,
    products,
  }
  return { kind: 'set', key: 'set:blb', date: '2026-12-11', release }
}

const precon = (slug: string, name: string) =>
  ({ slug, name, deck_type: 'Commander Deck' }) as PreconDeck
const product = (id: string, name: string) =>
  ({ id, name, product_type: 'bundle', set_code: 'blb' }) as Product

function mountEntry(entry: CalendarEntry, tenseAt?: number) {
  return mount(ReleaseEntry, {
    props: { game: 'mtg', entry, tenseAt },
    global: { plugins: [router] },
  })
}

describe('ReleaseEntry', () => {
  beforeEach(() => {
    vi.useFakeTimers()
    // Sale day, past local midnight everywhere west of UTC+7, before the 17:00Z start.
    vi.setSystemTime(new Date('2026-12-07T16:30:00Z'))
  })
  afterEach(() => {
    vi.useRealTimers()
  })

  it('keeps a scheduled drop "Releases" until the sale starts, then flips with tenseAt', async () => {
    const wrapper = mountEntry(dropEntry(SALE))
    expect(wrapper.text()).toContain('Releases')
    // No countdown and no timer of its own.
    expect(wrapper.find('[role="timer"]').exists()).toBe(false)
    expect(vi.getTimerCount()).toBe(0)

    await wrapper.setProps({ tenseAt: Date.parse('2026-12-07T17:00:00Z') })
    expect(wrapper.text()).toContain('Released')
    expect(wrapper.text()).not.toContain('Releases')
  })

  it('reads an unscheduled drop by its date alone', () => {
    const past = mountEntry(dropEntry(null, '2026-12-01'))
    expect(past.text()).toContain('Released')
    const ahead = mountEntry(dropEntry(null, '2026-12-11'))
    expect(ahead.text()).toContain('Releases')
    expect(ahead.text()).not.toContain('Queue')
  })

  it("says an upcoming unscheduled drop's sale time is unknown, and nothing more", () => {
    const ahead = mountEntry(dropEntry(null, '2026-12-11', true))
    expect(ahead.text()).toContain(SALE_TIME_UNKNOWN_NOTE)
    expect(ahead.text()).not.toMatch(/no (sale|queue)/i)
    // Release day itself: the time is still unknown. Judged at local noon on that day — the
    // note compares local calendar days, so the frozen UTC instant would be the 8th east of
    // UTC+7.
    const releaseDay = new Date(2026, 11, 7, 12).getTime()
    expect(mountEntry(dropEntry(null, '2026-12-07', true), releaseDay).text()).toContain(
      SALE_TIME_UNKNOWN_NOTE,
    )
  })

  it('adds no note to a past unknown drop, a scheduled drop or a straggler', () => {
    expect(mountEntry(dropEntry(null, '2026-12-01', true)).text()).not.toContain('Sale time')
    expect(mountEntry(dropEntry(SALE)).text()).not.toContain('Sale time')
    expect(mountEntry(dropEntry(null, '2026-12-11')).text()).not.toContain('Sale time')
  })

  describe('what the entry ships', () => {
    it('is collapsed by default behind a count of everything nested', () => {
      const products = Array.from({ length: 28 }, (_, i) => product(`p${i}`, `Product ${i}`))
      const wrapper = mountEntry(setEntry([precon('squirreled-away', 'Squirreled Away')], products))
      const toggle = wrapper.get('button')
      expect(toggle.attributes('aria-expanded')).toBe('false')
      expect(toggle.attributes('aria-controls')).toBeUndefined()
      // The full counts, not the cut-to-six shown on expanding.
      expect(toggle.text()).toContain('1 preconstructed deck · 28 sealed products')
      // The accessible name tells thirty identical toggles apart.
      expect(toggle.get('.sr-only').text()).toBe('shipped with Bloomburrow')
      expect(wrapper.text()).toContain('BLB · Expansion · 281 cards')
      expect(wrapper.text()).not.toContain('Squirreled Away')
      expect(wrapper.text()).not.toContain('Product 0')
      expect(wrapper.find('a[href="/sealed/mtg/p0"]').exists()).toBe(false)
    })

    it('pluralises each part on its own and omits an empty one', () => {
      expect(
        mountEntry(setEntry([], [product('p1', 'Bundle')]))
          .get('button')
          .text(),
      ).toContain('1 sealed product')
      const decks = mountEntry(setEntry([precon('a', 'A'), precon('b', 'B')], []))
      expect(decks.get('button').text()).toContain('2 preconstructed decks')
      expect(decks.get('button').text()).not.toContain('sealed')
    })

    it('expands to the linked lists and collapses again', async () => {
      const products = Array.from({ length: 8 }, (_, i) => product(`p${i}`, `Product ${i}`))
      const wrapper = mountEntry(setEntry([precon('squirreled-away', 'Squirreled Away')], products))
      const toggle = wrapper.get('button')

      await toggle.trigger('click')
      expect(toggle.attributes('aria-expanded')).toBe('true')
      const bodyId = toggle.attributes('aria-controls')
      expect(bodyId).toBeTruthy()
      const body = wrapper.get(`[id="${bodyId}"]`)
      expect(body.get('a[href="/decks/mtg/precons/squirreled-away"]').text()).toContain(
        'Squirreled Away',
      )
      expect(body.get('a[href="/sealed/mtg/p0"]').text()).toContain('Product 0')
      // The existing cut still applies once open.
      expect(body.findAll('a[href^="/sealed/mtg/p"]')).toHaveLength(6)
      expect(body.get('a[href="/sealed/mtg/sets/blb"]').text()).toContain('+2 more')

      await toggle.trigger('click')
      expect(toggle.attributes('aria-expanded')).toBe('false')
      expect(wrapper.find(`[id="${bodyId}"]`).exists()).toBe(false)
      expect(wrapper.text()).not.toContain('Squirreled Away')
    })

    it('renders no toggle for an entry that ships nothing', () => {
      expect(mountEntry(setEntry([], [])).find('button').exists()).toBe(false)
      expect(mountEntry(dropEntry(null)).find('button').exists()).toBe(false)
    })
  })
})
