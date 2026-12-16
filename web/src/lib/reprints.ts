// The reprint watch page's pure half: where it lives and the few client-side wordings it adds
// over the API's figures (how long ago a date was, a price ratio, a counted noun). Nothing here
// re-derives a figure the API computed; the dates and prices stay the API's own facts.

import { statsPagePath } from '@/lib/statsPages'

/** Where a game's reprint watch lives. */
export function reprintsPath(game: string): string {
  return statsPagePath(game, 'reprints')
}

/** How many rows a ranking shows before its "Show all" control. */
export const REPRINT_LIST_COLLAPSED = 10

/** Parse a `YYYY-MM-DD` day as a local calendar date (never a UTC instant, which would land on
 * the previous day west of Greenwich). `null` for a missing or malformed value. */
function parseDay(date: string | null | undefined): Date | null {
  if (!date || !/^\d{4}-\d{2}-\d{2}$/.test(date)) return null
  const parsed = new Date(`${date}T00:00:00`)
  return Number.isNaN(parsed.getTime()) ? null : parsed
}

/** Whole years from `date` to `now` (a birthday count: 2020-06-01 → 2026-05-31 is 5). `null`
 * for a missing/malformed date; negative for a future one. */
export function wholeYearsSince(date: string | null | undefined, now: Date): number | null {
  const then = parseDay(date)
  if (!then) return null
  let years = now.getFullYear() - then.getFullYear()
  const beforeAnniversary =
    now.getMonth() < then.getMonth() ||
    (now.getMonth() === then.getMonth() && now.getDate() < then.getDate())
  if (beforeAnniversary) years -= 1
  return years
}

/** "17 years ago" / "1 year ago" / "under a year ago", or "upcoming" for a date after `now`
 * (an announced reprint). `null` when the date is missing or malformed. */
export function sinceLabel(date: string | null | undefined, now: Date): string | null {
  const then = parseDay(date)
  if (!then) return null
  if (then.getTime() > now.getTime()) return 'upcoming'
  const years = wholeYearsSince(date, now) ?? 0
  if (years < 1) return 'under a year ago'
  return years === 1 ? '1 year ago' : `${years.toLocaleString()} years ago`
}

/** A `YYYY-MM-DD` day as a short, year-qualified date ("Mar 4, 2009"); the raw string when it
 * doesn't parse, `null` when missing. */
export function formatDay(date: string | null | undefined): string | null {
  if (!date) return null
  const parsed = parseDay(date)
  if (!parsed) return date
  return new Intl.DateTimeFormat(undefined, {
    month: 'short',
    day: 'numeric',
    year: 'numeric',
  }).format(parsed)
}

/** Just the year of a `YYYY-MM-DD` day ("2009"), `null` when missing or malformed. */
export function dayYear(date: string | null | undefined): string | null {
  return parseDay(date) ? date!.slice(0, 4) : null
}

/** A high/low price ratio as "12×" (one decimal under 10: "2.5×"), `null` when not finite. */
export function formatRatio(ratio: number): string | null {
  if (!Number.isFinite(ratio) || ratio <= 0) return null
  const digits = ratio < 10 ? 1 : 0
  const text = new Intl.NumberFormat(undefined, {
    maximumFractionDigits: digits,
    minimumFractionDigits: 0,
  }).format(ratio)
  return `${text}×`
}

/** "1 card" / "1,204 cards". */
export function countOf(n: number, singular: string, plural = `${singular}s`): string {
  return `${n.toLocaleString()} ${n === 1 ? singular : plural}`
}

/** A capped list's count line against the API's exact total: "The top 25 of 1,204 cards", or
 * "All 3 cards" when nothing was cut (just "1 card" for one). `null` for an empty list (its empty line says it). */
export function topOfLine(listed: number, total: number, noun: string): string | null {
  if (listed <= 0) return null
  if (total > listed) return `The top ${listed.toLocaleString()} of ${countOf(total, noun)}`
  return listed === 1 ? countOf(1, noun) : `All ${countOf(listed, noun)}`
}
