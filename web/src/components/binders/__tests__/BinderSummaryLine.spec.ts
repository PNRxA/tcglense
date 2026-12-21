import { describe, expect, it, vi } from 'vitest'
import { mount } from '@vue/test-utils'
import type { BinderDetail } from '@/lib/api'
import BinderSummaryLine from '../BinderSummaryLine.vue'

// The binder page's summary line: the cards and their value, then the gaps with what they're
// worth (after the binder's own value, so it never reads as part of it) and how many of them
// are unpriced. A gap value that is null prints the count alone, and the public read (every
// reservation-derived figure null) prints no gap at all.
vi.mock('@/composables/useCurrency', () => ({
  useCurrency: () => ({ formatUsd: (amount: string | null) => (amount ? `$${amount}` : null) }),
}))

function detail(over: Partial<BinderDetail['summary']> = {}): BinderDetail {
  return {
    id: 4,
    game: 'mtg',
    name: 'Set',
    description: null,
    color: '#64748b',
    rows: 3,
    cols: 3,
    cover_slots: 0,
    linked: true,
    is_public: false,
    handle: null,
    summary: {
      card_count: 2,
      value_usd: '8.00',
      unpriced_count: 0,
      missing_count: 0,
      reserved_count: 3,
      reserved_value_usd: '12.34',
      reserved_unpriced_count: 0,
      fillable_count: 0,
      ...over,
    },
    slots: [],
    reserved: [],
    created_at: '2024-01-01T00:00:00Z',
    updated_at: '2024-01-01T00:00:00Z',
  }
}

const line = (binder: BinderDetail, readonly = false) =>
  mount(BinderSummaryLine, { props: { binder, readonly } }).get('p').text().replace(/\s+/g, ' ')

describe('BinderSummaryLine', () => {
  it("shows the gaps' worth after the binder's own value", () => {
    const text = line(detail())
    expect(text).toContain('2 cards · 1 page · $8.00 · 3 gaps worth $12.34')
    expect(text).not.toContain('unpriced')
  })

  it('notes the unpriced gaps beside their value, like the cards', () => {
    const text = line(detail({ unpriced_count: 1, reserved_unpriced_count: 2 }))
    expect(text).toContain('$8.00 (1 unpriced) · 3 gaps worth $12.34 (2 unpriced)')
  })

  it('prints the gap count alone when no gap is priced', () => {
    const text = line(
      detail({ reserved_count: 2, reserved_value_usd: null, reserved_unpriced_count: 2 }),
    )
    expect(text).toMatch(/· 2 gaps$/)
    expect(text).not.toContain('worth')
    expect(text).not.toContain('unpriced')
  })

  it('words a single gap in the singular', () => {
    expect(line(detail({ reserved_count: 1, reserved_value_usd: '0.50' }))).toContain(
      '· 1 gap worth $0.50',
    )
  })

  it('keeps each fact whole, so a narrow line breaks only between facts', () => {
    // Each fact is an inline-block run that moves to the next line as a unit; the separator
    // ends the run before it behind a no-break space, so a dot never starts a line.
    const runs = mount(BinderSummaryLine, {
      props: { binder: detail({ unpriced_count: 1, reserved_unpriced_count: 2 }) },
    })
      .get('p')
      .findAll(':scope > span')
    expect(runs.every((run) => run.classes('inline-block'))).toBe(true)
    const raw = runs.map((run) => run.element.textContent ?? '')
    expect(raw.slice(0, -1).every((text) => text.endsWith('\u00a0·'))).toBe(true)
    expect(raw[raw.length - 1]).not.toContain('·')
    expect(raw.map((text) => text.replace(/\s+/g, ' ').replace(/ ·$/, ''))).toEqual([
      '2 cards',
      '1 page',
      '$8.00 (1 unpriced)',
      '3 gaps worth $12.34 (2 unpriced)',
    ])
  })

  it('shows no gap on the public read', () => {
    const text = line(
      detail({
        missing_count: null,
        reserved_count: null,
        reserved_value_usd: null,
        reserved_unpriced_count: null,
        fillable_count: null,
      }),
      true,
    )
    expect(text).toBe('2 cards · 1 page · $8.00')
  })
})
