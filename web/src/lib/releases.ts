import type {
  CardSet,
  ReleaseCalendar,
  ReleaseWindow,
  SecretLairDropRelease,
  SecretLairSale,
  SetRelease,
} from '@/lib/api'
import { parseReleaseDate } from '@/lib/releaseDate'
import { hasSaleStarted } from '@/lib/saleCountdown'

// The release calendar's pure half (issue #679): where the page lives, which window it asks
// the API for (and how the reader moves that window back through the catalog's history), and
// how the API's two date-ascending lists (sets, Secret Lair drops) fold into the month sections
// the view renders — months newest first, each split into its Sets and its Secret Lair
// releases, entries latest first within each — and how a `?type=` filter narrows them to the
// release types the reader picked. Nothing here is reactive — the view marries these
// to a query — and nothing here invents a date: every entry's `date` is the catalog's own. (A
// drop's `sale` — Wizards' usual sale schedule, decided by the API — only moves the tense and
// folds same-sale drops under one countdown; the countdown lives in `lib/saleCountdown.ts`. A
// drop the API flags `sale_time_unknown` gets one muted line instead, `saleTimeUnknownNote`.)

/** Where a game's release calendar lives. The nav registry, the all-games hub and the sitemap
 *  all build it from here. */
export function releasesPath(game: string): string {
  return `/releases/${encodeURIComponent(game)}`
}

/** The element id of the alert settings' release heads-up section — what the calendar's
 *  "get a heads-up" button deep-links to. Owned here so the button and the section can't
 *  drift apart on the spelling. */
export const RELEASE_HEADS_UP_ANCHOR = 'release-headsups'

/** The deep link itself: the alert settings page, scrolled to the release opt-ins. */
export const RELEASE_HEADS_UP_PATH = `/alerts#${RELEASE_HEADS_UP_ANCHOR}`

/** Months before the current one the window reaches back — "what just landed". */
export const MONTHS_BACK = 1

/** Months after the current one the window reaches forward — "what's coming". Together
 *  with `MONTHS_BACK` that's seven calendar months, comfortably inside the API's 366-day cap. */
export const MONTHS_AHEAD = 5

/** A date-only `YYYY-MM-DD` for a local calendar day (never `toISOString`, which would shift
 *  the day for any viewer not on UTC). */
export function isoDate(date: Date): string {
  const y = date.getFullYear()
  const m = String(date.getMonth() + 1).padStart(2, '0')
  const d = String(date.getDate()).padStart(2, '0')
  return `${y}-${m}-${d}`
}

/** How many calendar months one window spans: `MONTHS_BACK` + this month + `MONTHS_AHEAD`.
 *  Every window is this long — the default one and every one the reader pages or jumps to —
 *  so stepping by a whole window never overlaps or skips a month. */
export const WINDOW_MONTHS = MONTHS_BACK + MONTHS_AHEAD + 1

/** The `YYYY-MM` that is `delta` months after (or, negative, before) `key`. */
export function addMonths(key: string, delta: number): string {
  const [y, m] = key.split('-').map(Number)
  return monthKey(isoDate(new Date(y ?? 0, (m ?? 1) - 1 + delta, 1)))
}

/** The newest month of the default window: `MONTHS_AHEAD` months after today's. */
export function defaultTopMonth(today: Date): string {
  return addMonths(monthKey(isoDate(today)), MONTHS_AHEAD)
}

/**
 * The window the calendar asks for, **month-aligned**: the `WINDOW_MONTHS` calendar months
 * ending with `top` (the newest month shown), first day of the oldest through last day of
 * `top`. By default `top` is `MONTHS_AHEAD` months ahead, so the window runs from the start of
 * the month `MONTHS_BACK` ago. Aligned to month boundaries — rather than "today ± N days" — so
 * the request URL, and the CDN entry behind it, is the same for every visitor for a whole
 * calendar month, and a paged-back window is one shareable URL per `top`.
 */
export function calendarWindow(today: Date, top: string = defaultTopMonth(today)): ReleaseWindow {
  const [y, m] = top.split('-').map(Number)
  const year = y ?? today.getFullYear()
  const month = (m ?? 1) - 1
  const from = new Date(year, month - (WINDOW_MONTHS - 1), 1)
  // Day 0 of the month after the last one is that last month's final day.
  const to = new Date(year, month + 1, 0)
  return { from: isoDate(from), to: isoDate(to) }
}

/** A `?month=` query value as a `YYYY-MM` month key, or `null` when it isn't one (absent,
 *  repeated, malformed, a month outside 01–12, or a year below 1000 — `Date` reads years 0–99
 *  as 1900–1999, so such a key would window, label and link three different months). Never
 *  throws — a bad link is ignored. */
export function parseMonthParam(raw: unknown): string | null {
  if (typeof raw !== 'string') return null
  const match = /^(\d{4})-(\d{2})$/.exec(raw)
  if (!match) return null
  const month = Number(match[2])
  return Number(match[1]) >= 1000 && month >= 1 && month <= 12 ? raw : null
}

/** How far back and forward the reader can page. `earliest` is the month of the game's first
 *  dated set (`null` when there is no lower bound: the set list isn't known, or lists no dated
 *  set); `latest` is the default window's newest month, or a later dated set's month if the
 *  catalog already lists one (`null` while the set list isn't known — an unknown bound is
 *  unknown on both sides, so a `?month=` past the default top isn't pulled down to it). Only a
 *  navigation bound: the set list is wider than what the calendar admits, and that's fine. */
export interface MonthBounds {
  earliest: string | null
  latest: string | null
}

/** The navigation bounds from the game's set list (absent while it loads, or if it failed:
 *  both bounds unknown). */
export function calendarBounds(
  sets: readonly Pick<CardSet, 'released_at'>[] | undefined,
  today: Date,
): MonthBounds {
  if (!sets) return { earliest: null, latest: null }
  let earliest: string | null = null
  let latest = defaultTopMonth(today)
  for (const set of sets) {
    if (!set.released_at || !parseReleaseDate(set.released_at)) continue
    const key = monthKey(set.released_at)
    if (earliest === null || key < earliest) earliest = key
    if (key > latest) latest = key
  }
  return { earliest, latest }
}

/** `key` pulled inside the bounds (`YYYY-MM` keys order as strings); an unknown bound
 *  doesn't pull. */
export function clampMonth(key: string, bounds: MonthBounds): string {
  if (bounds.latest !== null && key > bounds.latest) return bounds.latest
  if (bounds.earliest !== null && key < bounds.earliest) return bounds.earliest
  return key
}

/** The newest month to show for a `?month=` value: the param when it parses, else the default,
 *  clamped into the bounds either way. */
export function resolveTopMonth(raw: unknown, today: Date, bounds: MonthBounds): string {
  return clampMonth(parseMonthParam(raw) ?? defaultTopMonth(today), bounds)
}

/** Where the Older / Newer buttons go from the window ending at `top` — one whole window per
 *  step — or `null` when that way is closed: Older once the window already reaches the first
 *  set's month, Newer once `top` is the latest bound (a step that would pass it lands on it).
 *  An unknown bound leaves its way open. */
export function windowSteps(
  top: string,
  bounds: MonthBounds,
): { older: string | null; newer: string | null } {
  const oldest = addMonths(top, -(WINDOW_MONTHS - 1))
  const older =
    bounds.earliest === null || oldest > bounds.earliest ? addMonths(top, -WINDOW_MONTHS) : null
  const newer =
    bounds.latest === null || top < bounds.latest
      ? clampMonth(addMonths(top, WINDOW_MONTHS), bounds)
      : null
  return { older, newer }
}

/** The route query for a window ending at `top`: none at all for the default window, so the
 *  plain `/releases/{game}` stays the one URL for "what's coming". */
export function monthQuery(top: string, today: Date): { month?: string } {
  return top === defaultTopMonth(today) ? {} : { month: top }
}

/** The years the jump picker offers, newest first (empty until both bounds are known). */
export function navigableYears(bounds: MonthBounds): number[] {
  if (bounds.earliest === null || bounds.latest === null) return []
  const first = Number(bounds.earliest.slice(0, 4))
  const years: number[] = []
  for (let year = Number(bounds.latest.slice(0, 4)); year >= first; year--) years.push(year)
  return years
}

/** The months of `year` inside the bounds, newest first, as `YYYY-MM` keys. */
export function navigableMonths(year: number, bounds: MonthBounds): string[] {
  const keys: string[] = []
  for (let month = 12; month >= 1; month--) {
    const key = `${String(year).padStart(4, '0')}-${String(month).padStart(2, '0')}`
    if (clampMonth(key, bounds) === key) keys.push(key)
  }
  return keys
}

/** Jumping to another year keeps the month of the year the reader is on, pulled into bounds
 *  (the first set's year starts late; the latest bound's year ends early). */
export function jumpToYear(year: number, top: string, bounds: MonthBounds): string {
  return clampMonth(`${String(year).padStart(4, '0')}${top.slice(4)}`, bounds)
}

/** One calendar entry: a set (with what it ships) or a Secret Lair drop, dated. */
export type CalendarEntry =
  | { kind: 'set'; key: string; date: string; release: SetRelease }
  | { kind: 'drop'; key: string; date: string; release: SecretLairDropRelease }

/** Which of a month's two groups an entry sits in: regular sets, or the Secret Lair line. */
export type ReleaseGroupKind = 'sets' | 'secret-lair'

/** One labelled group inside a month section, entries latest first. */
export interface ReleaseGroup {
  kind: ReleaseGroupKind
  label: string
  entries: CalendarEntry[]
}

/** One month section of the calendar. `calendarMonths` returns every month inside the window,
 *  an empty one included — except the months before the game's first set, which are left out.
 *  Whether an empty month is then shown ("nothing scheduled", so a gap reads as a fact) or
 *  dropped is the reader's display preference, applied last by `visibleCalendarMonths`. */
export interface CalendarMonth {
  /** `YYYY-MM`, the section key. */
  key: string
  /** e.g. "September 2026", in the viewer's locale. */
  label: string
  /** Whether this is the viewer's current month. */
  current: boolean
  /** Every entry of the month, latest first. */
  entries: CalendarEntry[]
  /** The same entries split Sets → Secret Lair; an empty group is left out. */
  groups: ReleaseGroup[]
  /** How many of the month's releases a type filter is hiding (0 unfiltered) — what tells a
   *  month with no *matching* release apart from a month with nothing in it at all. */
  hidden: number
}

/** Whether an entry belongs to the Secret Lair group: every drop, plus a set the API itself
 *  flags as a Secret Lair release (an `sl`-coded set such as The Zeta Set). Read off the API's
 *  own fields only — what counts as which kind of release is decided once, server-side. */
export function isSecretLairEntry(entry: CalendarEntry): boolean {
  return entry.kind === 'drop' || entry.release.secret_lair
}

const GROUP_LABEL: Readonly<Record<ReleaseGroupKind, string>> = {
  sets: 'Sets',
  'secret-lair': 'Secret Lair',
}

/** Split a month's (already ordered) entries into its non-empty groups, Sets first. */
export function releaseGroups(entries: readonly CalendarEntry[]): ReleaseGroup[] {
  const groups: ReleaseGroup[] = (['sets', 'secret-lair'] as const).map((kind) => ({
    kind,
    label: GROUP_LABEL[kind],
    entries: entries.filter((entry) => isSecretLairEntry(entry) === (kind === 'secret-lair')),
  }))
  return groups.filter((group) => group.entries.length > 0)
}

/** A month's split count for its header, e.g. "2 sets · 9 Secret Lair" (empty for a month
 *  with nothing — its body already says so). */
export function monthCountLabel(month: CalendarMonth): string {
  return month.groups
    .map((group) => {
      const n = group.entries.length
      return group.kind === 'sets' ? `${n} ${n === 1 ? 'set' : 'sets'}` : `${n} Secret Lair`
    })
    .join(' · ')
}

/** The `YYYY-MM` of a `YYYY-MM-DD`. */
export function monthKey(iso: string): string {
  return iso.slice(0, 7)
}

/** The locale label of a `YYYY-MM` month. */
export function monthLabel(key: string): string {
  const [y, m] = key.split('-').map(Number)
  return new Date(y ?? 0, (m ?? 1) - 1, 1).toLocaleDateString(undefined, {
    month: 'long',
    year: 'numeric',
  })
}

/** The short locale name of a `YYYY-MM` month's month alone, e.g. "Sep" — the jump picker's
 *  options and the in-view chips, where the year is already said. */
export function shortMonthLabel(key: string): string {
  const [y, m] = key.split('-').map(Number)
  return new Date(y ?? 0, (m ?? 1) - 1, 1).toLocaleDateString(undefined, { month: 'short' })
}

/** The element id of a month's section — what the in-view chips scroll to. */
export function monthAnchorId(key: string): string {
  return `releases-${key}`
}

/** Every `YYYY-MM` from the month of `from` through the month of `to`, inclusive. */
export function monthKeysBetween(from: string, to: string): string[] {
  const start = parseReleaseDate(from)
  const end = parseReleaseDate(to)
  if (!start || !end || end < start) return []
  const keys: string[] = []
  const cursor = new Date(start.getFullYear(), start.getMonth(), 1)
  const last = new Date(end.getFullYear(), end.getMonth(), 1)
  while (cursor <= last) {
    keys.push(monthKey(isoDate(cursor)))
    cursor.setMonth(cursor.getMonth() + 1)
  }
  return keys
}

/**
 * Fold the API's two lists into month sections, **newest month first** and entries **latest
 * first** within a month — the calendar reads top-down from its latest release, so the newest
 * release in each month is the first thing read. Each month is then split into its Sets and
 * Secret Lair groups (`releaseGroups`), each keeping that order. On a shared day a set precedes
 * a drop (a set is the bigger landmark), then by name. Every month of the window is present
 * even when empty — except, given `earliest` (the first set's month), the months before it:
 * nothing can be in the catalog before its first set, so they aren't shown as "not yet". (Hiding
 * the empty ones is a later, optional step: `visibleCalendarMonths`.)
 */
export function calendarMonths(
  calendar: ReleaseCalendar,
  today: Date,
  earliest: string | null = null,
): CalendarMonth[] {
  const entries: CalendarEntry[] = [
    ...calendar.sets.map<CalendarEntry>((release) => ({
      kind: 'set',
      key: `set:${release.set.code}`,
      date: release.released_at,
      release,
    })),
    ...calendar.secret_lair_drops.map<CalendarEntry>((release) => ({
      kind: 'drop',
      key: `drop:${release.slug}`,
      date: release.released_at,
      release,
    })),
  ]
  entries.sort(
    (a, b) =>
      b.date.localeCompare(a.date) ||
      kindRank(a) - kindRank(b) ||
      entryName(a).localeCompare(entryName(b)),
  )

  const byMonth = new Map<string, CalendarEntry[]>()
  for (const key of monthKeysBetween(calendar.from, calendar.to)) byMonth.set(key, [])
  for (const entry of entries) {
    const key = monthKey(entry.date)
    // An entry outside the window's months (the API never sends one) still gets a home
    // rather than being dropped on the floor.
    const bucket = byMonth.get(key) ?? []
    bucket.push(entry)
    byMonth.set(key, bucket)
  }

  const currentKey = monthKey(isoDate(today))
  return [...byMonth.entries()]
    .filter(([key, monthEntries]) => earliest === null || key >= earliest || monthEntries.length)
    .sort(([a], [b]) => b.localeCompare(a))
    .map(([key, monthEntries]) => ({
      key,
      label: monthLabel(key),
      current: key === currentKey,
      entries: monthEntries,
      groups: releaseGroups(monthEntries),
      hidden: 0,
    }))
}

/** One thing a month section renders: a lone entry, or a Secret Lair **sale group** — the
 *  drops that share one still-ahead sale instant, under one countdown. */
export type MonthItem =
  | { kind: 'entry'; key: string; entry: CalendarEntry }
  | { kind: 'sale'; key: string; sale: SecretLairSale; entries: CalendarEntry[] }

/**
 * Fold a list of entries (in `calendarMonths` order — a month's, or one of its groups') into
 * what the view renders: each run of drops sharing one `sale.starts_at` that hasn't started by
 * `now` (epoch ms) becomes one sale group — a superdrop lists many drops on one sale day (a
 * Monday, or a confirmed off-Monday online sale day such as a Wednesday Doomsdrop), and they
 * share one countdown rather than each repeating it. Same-sale drops are contiguous: one sale
 * instant is one date, entries are latest first by date, and on a shared day every set — a
 * Secret Lair set included, in the Secret Lair group — sorts before the day's drops, which then
 * sort by name. So a run is grouped as it's walked, and splitting a month into its groups or
 * narrowing it by type (both order-preserving filters) never breaks one. Anything else — a set,
 * a drop with no schedule, a drop whose sale has started — stays a lone entry, and so does a
 * whole group once its sale starts (the countdown is over, the rows stay).
 */
export function monthItems(entries: CalendarEntry[], now: number): MonthItem[] {
  const items: MonthItem[] = []
  for (const entry of entries) {
    const sale = entry.kind === 'drop' ? entry.release.sale : null
    if (!sale || hasSaleStarted(sale, now)) {
      items.push({ kind: 'entry', key: entry.key, entry })
      continue
    }
    const last = items[items.length - 1]
    if (last?.kind === 'sale' && last.sale.starts_at === sale.starts_at) {
      last.entries.push(entry)
    } else {
      items.push({ kind: 'sale', key: `sale:${entry.key}`, sale, entries: [entry] })
    }
  }
  return items
}

function kindRank(entry: CalendarEntry): number {
  return entry.kind === 'set' ? 0 : 1
}

/** The display name of an entry — the set's, or the drop's title. */
export function entryName(entry: CalendarEntry): string {
  return entry.kind === 'set' ? entry.release.set.name : entry.release.title
}

/** Whether an entry is still ahead of `today`. A date-only compare, so release day itself
 *  reads as released — except a drop with a sale schedule, which is upcoming until its sale
 *  starts (the same instant its chip and countdown flip on). */
export function isUpcoming(entry: CalendarEntry, today: Date): boolean {
  if (entry.kind === 'drop' && entry.release.sale) {
    const start = Date.parse(entry.release.sale.starts_at)
    if (!Number.isNaN(start)) return today.getTime() < start
  }
  return entry.date > isoDate(today)
}

/** The muted line a drop with no usual sale schedule carries (issue #750): its sale time is not
 *  known — never "no sale" or "no queue", which the calendar can't know either. */
export const SALE_TIME_UNKNOWN_NOTE = "Sale time not known — not on Wizards' usual Monday schedule"

/** The sale-time-unknown line for `entry` at `now` (epoch ms), or `null`: only a drop the API
 *  flags `sale_time_unknown` (listed on its first date, no usual schedule) whose date is today
 *  or later — on release day itself the time is still unknown, so the line stays until the
 *  date has passed; a past drop shows nothing new. Date-only, local, like `isUpcoming`. */
export function saleTimeUnknownNote(entry: CalendarEntry, now: number): string | null {
  if (entry.kind !== 'drop' || !entry.release.sale_time_unknown) return null
  return entry.date >= isoDate(new Date(now)) ? SALE_TIME_UNKNOWN_NOTE : null
}

/** Where an entry's own page is: a set's catalog page, or the Secret Lair set page filtered
 *  to the drop (the by-drop view's own `?drop=` title filter). */
export function entryPath(game: string, entry: CalendarEntry): string {
  const g = encodeURIComponent(game)
  if (entry.kind === 'set') return `/cards/${g}/sets/${encodeURIComponent(entry.release.set.code)}`
  const search = new URLSearchParams({ drop: entry.release.title })
  return `/cards/${g}/sets/${encodeURIComponent(entry.release.set_code)}?${search}`
}

/** What an entry is, as a chip: the classification the heads-ups use, worded the same way
 *  the alert settings word their opt-ins. */
export function entryKindLabel(entry: CalendarEntry): string {
  if (entry.kind === 'drop') return 'Secret Lair drop'
  return entry.release.secret_lair ? 'Secret Lair set' : 'Set'
}

/** Human labels for the set types the calendar admits (Scryfall's `set_type` vocabulary).
 *  An unlisted slug is humanised generically rather than shown raw. */
const SET_TYPE_LABEL: Readonly<Record<string, string>> = {
  core: 'Core set',
  expansion: 'Expansion',
  commander: 'Commander',
  draft_innovation: 'Draft innovation',
  masters: 'Masters',
  funny: 'Un-set',
  box: 'Box set',
}

export function setTypeLabel(slug: string | null | undefined): string | null {
  if (!slug) return null
  const known = SET_TYPE_LABEL[slug]
  if (known) return known
  const words = slug.replace(/_/g, ' ').trim()
  return words ? words.charAt(0).toUpperCase() + words.slice(1) : null
}

// The release-type filter (the navigator's "Type" row): one key per entry, read off the API's
// own fields only — `secret_lair` for a drop or a set the API flags as a Secret Lair release
// (the same split the month groups make), else the set's `set_type` slug. Never a name or code.

/** The type key of every Secret Lair release, drop or set. */
export const SECRET_LAIR_TYPE = 'secret_lair'

/** The key of a set the API sent without a `set_type` (the calendar's allow-list never does). */
export const OTHER_TYPE = 'other'

/** The filter's known vocabulary, in the order it's offered: the set types the calendar admits
 *  (the server's `ANNOUNCEABLE_SET_TYPES`, in its order), then Secret Lair. Offered whether or
 *  not the loaded window holds one, so the row doesn't reshuffle while the reader pages. */
export const RELEASE_TYPE_ORDER: readonly string[] = [
  'core',
  'expansion',
  'commander',
  'draft_innovation',
  'masters',
  'funny',
  'box',
  SECRET_LAIR_TYPE,
]

/** An entry's type key. */
export function entryTypeKey(entry: CalendarEntry): string {
  if (entry.kind === 'drop' || entry.release.secret_lair) return SECRET_LAIR_TYPE
  return entry.release.set.set_type || OTHER_TYPE
}

/** A type key as the filter labels it. */
export function releaseTypeLabel(key: string): string {
  if (key === SECRET_LAIR_TYPE) return 'Secret Lair'
  return setTypeLabel(key) ?? key
}

/** One option of the type filter: its key, its label and how many of the loaded window's
 *  releases are of that type (unfiltered — what selecting it would show). */
export interface ReleaseTypeOption {
  key: string
  label: string
  count: number
}

/** The filter's options for the loaded window's entries: the known vocabulary in its order,
 *  then any other slug that actually appears (humanised, by label) — so an unexpected set type
 *  is still reachable — with Secret Lair kept last. */
export function releaseTypeOptions(entries: readonly CalendarEntry[]): ReleaseTypeOption[] {
  const counts = new Map<string, number>()
  for (const entry of entries) {
    const key = entryTypeKey(entry)
    counts.set(key, (counts.get(key) ?? 0) + 1)
  }
  const option = (key: string) => ({
    key,
    label: releaseTypeLabel(key),
    count: counts.get(key) ?? 0,
  })
  const extra = [...counts.keys()]
    .filter((key) => !RELEASE_TYPE_ORDER.includes(key))
    .map(option)
    .sort((a, b) => a.label.localeCompare(b.label))
  const known = RELEASE_TYPE_ORDER.filter((key) => key !== SECRET_LAIR_TYPE).map(option)
  return [...known, ...extra, option(SECRET_LAIR_TYPE)]
}

const TYPE_SLUG = /^[a-z][a-z0-9_]*$/

/** A `?type=` query value as its slugs: comma-separated, trimmed, lowercased, de-duplicated; a
 *  repeated key is read as one list. Anything that isn't a slug is dropped — never throws. */
export function parseTypeParam(raw: unknown): string[] {
  const parts = (Array.isArray(raw) ? raw : [raw])
    .filter((value): value is string => typeof value === 'string')
    .flatMap((value) => value.split(','))
    .map((value) => value.trim().toLowerCase())
    .filter((value) => TYPE_SLUG.test(value))
  return [...new Set(parts)]
}

/** The selection a `?type=` value makes against the filter's options, in their order: a slug
 *  no option offers (a typo, or a type the window doesn't hold) is ignored rather than
 *  filtering everything away behind a chip the reader can't see to clear. */
export function selectedReleaseTypes(
  raw: unknown,
  options: readonly ReleaseTypeOption[],
): string[] {
  const parsed = new Set(parseTypeParam(raw))
  return options.filter((option) => parsed.has(option.key)).map((option) => option.key)
}

/** The `?type=` value for a selection, in the options' order (`undefined` — no param — when
 *  nothing is selected, which means every type). */
export function serialiseTypeParam(
  keys: readonly string[],
  options: readonly ReleaseTypeOption[],
): string | undefined {
  const chosen = new Set(keys)
  const value = options
    .filter((option) => chosen.has(option.key))
    .map((option) => option.key)
    .join(',')
  return value || undefined
}

/** The page header's release count: "16 releases", or with a type filter on, "3 of 16
 *  releases match the type filter" — so a filtered number never reads as the whole window. */
export function releaseCountLabel(shown: number, total: number, filtered: boolean): string {
  const noun = total === 1 ? 'release' : 'releases'
  if (!filtered) return `${total} ${noun}`
  return `${shown} of ${total} ${noun} ${shown === 1 ? 'matches' : 'match'} the type filter`
}

/** The month sections narrowed to the selected types (all of them when nothing is selected):
 *  every month stays, its entries and groups filtered, and `hidden` counts what the filter
 *  took out. */
export function filterCalendarMonths(
  months: readonly CalendarMonth[],
  selected: readonly string[],
): CalendarMonth[] {
  if (!selected.length) return [...months]
  const keep = new Set(selected)
  return months.map((month) => {
    const entries = month.entries.filter((entry) => keep.has(entryTypeKey(entry)))
    return {
      ...month,
      entries,
      groups: releaseGroups(entries),
      hidden: month.entries.length - entries.length + month.hidden,
    }
  })
}

/** The months the view renders — sections and navigator chips alike: all of them, or with
 *  `hideEmpty` (the reader's preference, on by default) only those with an entry to show. Runs
 *  after `filterCalendarMonths`, so a month the type filter emptied goes too. */
export function visibleCalendarMonths(
  months: readonly CalendarMonth[],
  hideEmpty: boolean,
): CalendarMonth[] {
  return hideEmpty ? months.filter((month) => month.entries.length > 0) : [...months]
}
