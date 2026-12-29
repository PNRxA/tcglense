import type { ReleaseCalendar } from '@/lib/api'
import {
  calendarMonths,
  entryName,
  entryPath,
  isSecretLairEntry,
  isUpcoming,
  releasesPath,
  type ReleaseGroupKind,
} from '@/lib/releases'

// The release calendar boiled down to Home's short "coming up" list.

export interface UpcomingRelease {
  key: string
  date: string
  name: string
  to: string
}

/**
 * The releases still ahead of `today`, soonest first — all of them, or one of the calendar's two
 * groups (`kind`). In the mixed list, Secret Lair drops listed for one day are one row — a
 * superdrop is a dozen drops, and would push every set off the list — that opens the calendar;
 * a drop alone on its day, like a set, opens its own page. A Secret Lair list names every drop.
 */
export function upcomingReleases(
  calendar: ReleaseCalendar,
  game: string,
  today: Date,
  kind?: ReleaseGroupKind,
): UpcomingRelease[] {
  const entries = calendarMonths(calendar, today)
    .flatMap((month) => month.entries)
    .filter((entry) => isUpcoming(entry, today))
    .filter((entry) => !kind || isSecretLairEntry(entry) === (kind === 'secret-lair'))
    .sort((a, b) => a.date.localeCompare(b.date))
  const dropsOn = new Map<string, number>()
  for (const entry of entries) {
    if (!kind && entry.kind === 'drop') dropsOn.set(entry.date, (dropsOn.get(entry.date) ?? 0) + 1)
  }

  const rows = new Map<string, UpcomingRelease>()
  for (const entry of entries) {
    const drops = entry.kind === 'drop' ? (dropsOn.get(entry.date) ?? 0) : 0
    const row: UpcomingRelease =
      drops > 1
        ? {
            key: `drops:${entry.date}`,
            date: entry.date,
            name: `${drops} Secret Lair drops`,
            to: releasesPath(game),
          }
        : {
            key: entry.key,
            date: entry.date,
            name: entryName(entry),
            to: entryPath(game, entry),
          }
    if (!rows.has(row.key)) rows.set(row.key, row)
  }
  return [...rows.values()]
}
