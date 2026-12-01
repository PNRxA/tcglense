import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { defineComponent, nextTick } from 'vue'
import { mount } from '@vue/test-utils'
import { createMemoryHistory, createRouter } from 'vue-router'
import ReleaseEntry from '@/components/releases/ReleaseEntry.vue'
import type { CardSet, SecretLairDropRelease, SecretLairSale } from '@/lib/api'
import type { CalendarEntry } from '@/lib/releases'

// A drop with a sale schedule shows when the queue opens, when the sale starts and a live
// countdown to the next of the two; it goes away once the sale starts, taking the chip's
// tense with it. A drop without a schedule, and a set, show none.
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

function dropEntry(sale: SecretLairSale | null, date = '2026-12-07'): CalendarEntry {
  const release: SecretLairDropRelease = {
    slug: 'monday-drop',
    title: 'Monday Drop',
    set_code: 'sld',
    released_at: date,
    products: [],
    sale,
  }
  return { kind: 'drop', key: 'drop:monday-drop', date, release }
}

function mountEntry(entry: CalendarEntry) {
  return mount(ReleaseEntry, { props: { game: 'mtg', entry }, global: { plugins: [router] } })
}

describe('ReleaseEntry sale countdown', () => {
  beforeEach(() => {
    vi.useFakeTimers()
  })
  afterEach(() => {
    vi.useRealTimers()
  })

  it('counts down to the queue, then to the sale, then gets out of the way', async () => {
    vi.setSystemTime(new Date('2026-12-04T12:00:00Z'))
    const wrapper = mountEntry(dropEntry(SALE))

    // Both instants, machine-readable, and the countdown to the next one.
    const times = wrapper.findAll('time')
    expect(times.map((t) => t.attributes('datetime'))).toEqual([
      SALE.queue_opens_at,
      SALE.starts_at,
    ])
    expect(wrapper.text()).toContain('Queue opens in')
    expect(wrapper.get('[role="timer"]').text()).toBe('3d 4h')
    expect(wrapper.text()).toContain('Sale starts')
    expect(wrapper.text()).toContain("Wizards' usual Secret Lair schedule")
    expect(wrapper.find('[aria-live]').exists()).toBe(false)
    expect(wrapper.text()).toContain('Releases')

    // Into the queue hour: the countdown now targets the sale start.
    vi.setSystemTime(new Date('2026-12-07T16:47:55Z'))
    vi.advanceTimersByTime(1000)
    await nextTick()
    expect(wrapper.text()).toContain('Queue open')
    expect(wrapper.text()).toContain('Sale starts in')
    expect(wrapper.get('[role="timer"]').text()).toBe('12m 04s')
    // Sale day past local midnight, before the start: the chip still says it's due.
    expect(wrapper.text()).toContain('Releases')

    // The start passes: the countdown unmounts and the chip flips with it.
    vi.setSystemTime(new Date('2026-12-07T17:00:00Z'))
    vi.advanceTimersByTime(1000)
    await nextTick()
    await nextTick()
    expect(wrapper.find('[role="timer"]').exists()).toBe(false)
    expect(wrapper.find('time').exists()).toBe(false)
    expect(wrapper.text()).toContain('Released')
    // No clock left running once nothing counts down.
    expect(vi.getTimerCount()).toBe(0)
    wrapper.unmount()
  })

  it('shows no countdown for a sale already under way at load', () => {
    vi.setSystemTime(new Date('2026-12-07T18:00:00Z'))
    const wrapper = mountEntry(dropEntry(SALE))
    expect(wrapper.find('[role="timer"]').exists()).toBe(false)
    expect(wrapper.text()).toContain('Released')
    expect(vi.getTimerCount()).toBe(0)
    wrapper.unmount()
  })

  it('shows no schedule for an unscheduled drop or a set, and runs no clock', () => {
    vi.setSystemTime(new Date('2026-07-01T12:00:00Z'))
    const unscheduled = mountEntry(dropEntry(null, '2026-07-17'))
    expect(unscheduled.find('[role="timer"]').exists()).toBe(false)
    expect(unscheduled.text()).not.toContain('Queue')

    const set: CalendarEntry = {
      kind: 'set',
      key: 'set:slz',
      date: '2026-09-02',
      release: {
        set: { code: 'slz', name: 'The Zeta Set', set_type: 'box' } as CardSet,
        released_at: '2026-09-02',
        secret_lair: true,
        precons: [],
        products: [],
      },
    }
    const setRow = mountEntry(set)
    expect(setRow.text()).not.toContain('Queue')
    expect(vi.getTimerCount()).toBe(0)
    unscheduled.unmount()
    setRow.unmount()
  })
})
