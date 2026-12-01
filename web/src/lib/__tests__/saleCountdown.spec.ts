import { describe, expect, it } from 'vitest'
import {
  formatCountdown,
  formatSaleInstant,
  hasSaleStarted,
  saleCountdown,
} from '@/lib/saleCountdown'

// A PST Monday as the API ships it: the sale at 9 a.m. PT (17:00Z), the pre-queue at 8.
const sale = { queue_opens_at: '2026-12-07T16:00:00Z', starts_at: '2026-12-07T17:00:00Z' }
const at = (iso: string) => Date.parse(iso)

describe('saleCountdown', () => {
  it('counts down to the queue, then to the sale, then is over', () => {
    const before = saleCountdown(sale, at('2026-12-04T12:00:00Z'))
    expect(before?.phase).toBe('before-queue')
    expect(before?.remainingMs).toBe(at('2026-12-07T16:00:00Z') - at('2026-12-04T12:00:00Z'))

    const queue = saleCountdown(sale, at('2026-12-07T16:00:00Z'))
    expect(queue?.phase).toBe('queue-open')
    expect(queue?.remainingMs).toBe(60 * 60 * 1000)

    const live = saleCountdown(sale, at('2026-12-07T17:00:00Z'))
    expect(live?.phase).toBe('live')
    expect(live?.remainingMs).toBe(0)
    expect(live?.startsAt.toISOString()).toBe('2026-12-07T17:00:00.000Z')
  })

  it('declines an unparseable schedule, which never counts as pending', () => {
    expect(saleCountdown({ ...sale, starts_at: 'nope' }, 0)).toBeNull()
    expect(hasSaleStarted({ ...sale, queue_opens_at: '' }, 0)).toBe(true)
  })

  it('reports whether the start has passed', () => {
    expect(hasSaleStarted(sale, at('2026-12-07T16:59:59Z'))).toBe(false)
    expect(hasSaleStarted(sale, at('2026-12-07T17:00:00Z'))).toBe(true)
  })
})

describe('formatCountdown', () => {
  const s = 1000
  const m = 60 * s
  const h = 60 * m
  const d = 24 * h

  it('is coarse far out and shows seconds only up close', () => {
    expect(formatCountdown(3 * d + 4 * h + 59 * m)).toBe('3d 4h')
    expect(formatCountdown(1 * d)).toBe('1d 0h')
    expect(formatCountdown(4 * h + 5 * m + 30 * s)).toBe('4h 05m')
    expect(formatCountdown(12 * m + 5 * s)).toBe('12m 05s')
    expect(formatCountdown(45 * s)).toBe('45s')
  })

  it('rounds up to the second and floors at zero', () => {
    expect(formatCountdown(1)).toBe('1s')
    expect(formatCountdown(59 * m + 59 * s + 1)).toBe('1h 00m')
    expect(formatCountdown(0)).toBe('0s')
    expect(formatCountdown(-5000)).toBe('0s')
  })
})

describe('formatSaleInstant', () => {
  it('reads in the viewer zone with weekday, date and a short zone name', () => {
    const start = new Date(sale.starts_at)
    expect(formatSaleInstant(start, { locale: 'en-US', timeZone: 'America/Los_Angeles' })).toBe(
      'Mon, Dec 7, 9:00 AM PST',
    )
    // A viewer in Sydney sees the next calendar day.
    expect(formatSaleInstant(start, { locale: 'en-US', timeZone: 'Australia/Sydney' })).toMatch(
      /^Tue, Dec 8, 4:00 AM (GMT\+11|AEDT)$/,
    )
  })
})
