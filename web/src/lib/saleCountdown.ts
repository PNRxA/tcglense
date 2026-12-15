import type { SecretLairSale } from '@/lib/api'

// The Secret Lair sale countdown's pure half. The API decides the schedule once
// (`catalog::releases::secret_lair_sale_schedule`: 9 a.m. Pacific on a drop dated on a Monday or
// on a confirmed off-Monday online sale day, the pre-queue an hour earlier) and ships it as two
// UTC instants; this file only says where `now` sits between them and how to word the gap.
// Nothing here reads the clock — the caller passes `now`, so the phases are testable with fixed
// dates.

/** Where a sale stands relative to `now`. */
export type SalePhase =
  /** The pre-queue hasn't opened yet: count down to it. */
  | 'before-queue'
  /** The pre-queue is open (spots are randomized at the start): count down to the sale. */
  | 'queue-open'
  /** The usual start has passed. Says nothing about stock — only that the countdown is over. */
  | 'live'

export interface SaleCountdown {
  phase: SalePhase
  queueOpensAt: Date
  startsAt: Date
  /** Milliseconds until the next instant (queue opening, then sale start); 0 once live. */
  remainingMs: number
}

/** The muted line that anchors the times to their source: Wizards' usual schedule (the Secret
 *  Lair Queue FAQ), worded as a convention, not a promise. */
export const SALE_SCHEDULE_NOTE =
  "Wizards' usual Secret Lair schedule: the queue opens at 8 a.m. PT and the sale starts at " +
  '9 a.m. PT; everyone queued before the start gets a random spot.'

function instant(raw: string): Date | null {
  const date = new Date(raw)
  return Number.isNaN(date.getTime()) ? null : date
}

/** The phase of `sale` at `now` (epoch ms), or `null` when an instant doesn't parse — a
 *  countdown to a bad date is worse than none. */
export function saleCountdown(sale: SecretLairSale, now: number): SaleCountdown | null {
  const queueOpensAt = instant(sale.queue_opens_at)
  const startsAt = instant(sale.starts_at)
  if (!queueOpensAt || !startsAt) return null
  const queue = queueOpensAt.getTime()
  const start = startsAt.getTime()
  const at = (phase: SalePhase, remainingMs: number) => ({
    phase,
    queueOpensAt,
    startsAt,
    remainingMs,
  })
  if (now < queue) return at('before-queue', queue - now)
  if (now < start) return at('queue-open', start - now)
  return at('live', 0)
}

/** Whether the usual start of `sale` is at or before `now` (an unparseable sale counts as
 *  started, so nothing ticks toward it). */
export function hasSaleStarted(sale: SecretLairSale, now: number): boolean {
  return (saleCountdown(sale, now)?.phase ?? 'live') === 'live'
}

const SECOND = 1000
const MINUTE = 60 * SECOND
const HOUR = 60 * MINUTE
const DAY = 24 * HOUR

const pad = (n: number) => String(n).padStart(2, '0')

/**
 * A countdown, coarse far out and fine up close: `3d 4h` (a day or more), `4h 05m` (an hour
 * or more), `12m 05s`, `45s`. Rounded **up** to the second, so it never reads `0s` while time
 * remains and reaches zero exactly as the phase flips.
 */
export function formatCountdown(ms: number): string {
  const total = Math.max(0, Math.ceil(ms / SECOND)) * SECOND
  const days = Math.floor(total / DAY)
  const hours = Math.floor((total % DAY) / HOUR)
  const minutes = Math.floor((total % HOUR) / MINUTE)
  const seconds = Math.floor((total % MINUTE) / SECOND)
  if (days) return `${days}d ${hours}h`
  if (hours) return `${hours}h ${pad(minutes)}m`
  if (minutes) return `${minutes}m ${pad(seconds)}s`
  return `${seconds}s`
}

/** An instant in the viewer's own time zone with its weekday and date — a viewer in Australia
 *  sees the next calendar day — and a short zone name, e.g. `Mon, Dec 7, 9:00 AM PST`.
 *  `locale` / `timeZone` default to the viewer's; tests pin them. */
export function formatSaleInstant(
  date: Date,
  options: { locale?: string; timeZone?: string } = {},
): string {
  return date.toLocaleString(options.locale, {
    weekday: 'short',
    month: 'short',
    day: 'numeric',
    hour: 'numeric',
    minute: '2-digit',
    timeZoneName: 'short',
    timeZone: options.timeZone,
  })
}
