import type { LocationQuery, LocationQueryRaw } from 'vue-router'
import type { MarketTotal, TrendBucket, TrendMinPrice, TrendStats, TrendWindow } from '@/lib/api'
import { bucketLabel } from '@/lib/holdingBreakdown'
import {
  CHANGE_WINDOW_OPTIONS,
  DEFAULT_CHANGE_WINDOW,
  changeDirection,
  formatSignedMoney,
  formatSignedPct,
  type StatChange,
} from '@/lib/valueChange'

// The market-trends page's pure half: where the page lives, the URL state it keeps (window,
// singles/sealed, the $/% ranking and the percentage floor), and the wording of the API's
// bucket keys. Nothing here is reactive — `composables/useTrends.ts` marries these to the
// route and the query — and nothing here re-derives a figure the API already computed.

/** Where a game's market trends live. The nav registry, the all-games hub and the sitemap
 *  (`pages_body` in api/src/handlers/sitemap.rs) all build this path. */
export function trendsPath(game: string): string {
  return `/trends/${encodeURIComponent(game)}`
}

/** The six windows the trends endpoint answers, in picker order — the collection's window
 * vocabulary (`CHANGE_WINDOW_OPTIONS`: same labels, same order) without `all_time`, which the
 * catalog-wide endpoint refuses. */
export const TREND_WINDOW_OPTIONS = CHANGE_WINDOW_OPTIONS.filter(
  (opt): opt is (typeof CHANGE_WINDOW_OPTIONS)[number] & { value: TrendWindow } =>
    opt.value !== 'all_time',
)

/** The window the page opens on — a week, as the collection movers do (and the API default). */
export const DEFAULT_TREND_WINDOW: TrendWindow = DEFAULT_CHANGE_WINDOW as TrendWindow

/** The percentage lists' baseline floors, in picker order. */
export const TREND_MIN_PRICE_OPTIONS: readonly { value: TrendMinPrice; label: string }[] = [
  { value: 1, label: '$1+' },
  { value: 5, label: '$5+' },
  { value: 20, label: '$20+' },
  { value: 100, label: '$100+' },
]

export const DEFAULT_TREND_MIN_PRICE: TrendMinPrice = 1

/** Which series the page shows: card printings or sealed products. */
export type TrendKind = 'singles' | 'sealed'

/** How the movers are ranked: by dollar change or by percent change. */
export type TrendRank = 'usd' | 'pct'

/** The page's whole URL state, every field resolved (a missing or malformed param is the
 * default, never an error — a hand-edited link still lands somewhere sensible). */
export interface TrendsParams {
  window: TrendWindow
  kind: TrendKind
  rank: TrendRank
  minPrice: TrendMinPrice
}

function first(value: LocationQuery[string] | undefined): string | null {
  const raw = Array.isArray(value) ? value[0] : value
  return typeof raw === 'string' ? raw : null
}

/** A raw window string (a URL param, or the window a response says it answered) as a trends
 * window, or `null` when it isn't one. */
export function asTrendWindow(value: string | null | undefined): TrendWindow | null {
  return TREND_WINDOW_OPTIONS.find((opt) => opt.value === value)?.value ?? null
}

/** Read the page's state off the route query. */
export function parseTrendsQuery(query: LocationQuery): TrendsParams {
  const min = Number(first(query.min))
  return {
    window: asTrendWindow(first(query.window)) ?? DEFAULT_TREND_WINDOW,
    kind: first(query.kind) === 'sealed' ? 'sealed' : 'singles',
    rank: first(query.rank) === 'pct' ? 'pct' : 'usd',
    minPrice:
      TREND_MIN_PRICE_OPTIONS.find((opt) => opt.value === min)?.value ?? DEFAULT_TREND_MIN_PRICE,
  }
}

/**
 * The route query for a state, every default left out (so the plain path is the default view)
 * and every key this page doesn't own kept (the shared card modal's `?card=` among them). The
 * floor is kept through a switch to the $ ranking (where it changes nothing on screen), so
 * switching back to % finds it where the reader left it.
 */
export function trendsQuery(params: TrendsParams, current: LocationQuery = {}): LocationQueryRaw {
  const query: LocationQueryRaw = { ...current }
  for (const key of ['window', 'kind', 'rank', 'min']) delete query[key]
  if (params.window !== DEFAULT_TREND_WINDOW) query.window = params.window
  if (params.kind !== 'singles') query.kind = params.kind
  if (params.rank !== 'usd') query.rank = params.rank
  if (params.minPrice !== DEFAULT_TREND_MIN_PRICE) query.min = String(params.minPrice)
  return query
}

/** How many movers each side shows before the "Show more" control expands the pair to the
 * whole list the API sent. */
export const TREND_MOVERS_COLLAPSED = 5

/** The five price tiers' wording, keyed as the API sends them (on the baseline price). */
const PRICE_TIER_LABELS: Record<string, string> = {
  under_1: 'Under $1',
  '1_to_5': '$1 – $5',
  '5_to_20': '$5 – $20',
  '20_to_100': '$20 – $100',
  '100_plus': '$100+',
}

/** A price-tier key's label; an unknown key renders as itself. */
export function priceTierLabel(key: string): string {
  return PRICE_TIER_LABELS[key] ?? key
}

/** A rarity key's label — the collection breakdown's wording, so the two surfaces agree. */
export function rarityLabel(key: string): string {
  return bucketLabel('rarity', key)
}

/** A breakdown row ready to render: its label plus the API's stats. */
export interface TrendBucketRow {
  key: string
  label: string
  stats: TrendStats
}

export function bucketRows(
  buckets: readonly TrendBucket[],
  label: (key: string) => string,
): TrendBucketRow[] {
  return buckets.map((bucket) => ({
    key: bucket.key,
    label: label(bucket.key),
    stats: bucket.stats,
  }))
}

/** The up / unchanged / down shares of a market's priced items, as percentages summing to 100
 * (all zero when nothing is priced) — the breadth bar's segment widths. */
export function breadthShares(stats: TrendStats): { up: number; unchanged: number; down: number } {
  const total = stats.up + stats.down + stats.unchanged
  if (total <= 0) return { up: 0, unchanged: 0, down: 0 }
  return {
    up: (stats.up / total) * 100,
    unchanged: (stats.unchanged / total) * 100,
    down: (stats.down / total) * 100,
  }
}

/** A `YYYY-MM-DD` snapshot date as a short, year-qualified date ("Dec 8, 2026") — the header's
 * "as of … compared with …" line spans windows up to three years, so the year matters. */
export function formatTrendDate(date: string): string {
  const parsed = new Date(`${date}T00:00:00`)
  if (Number.isNaN(parsed.getTime())) return date
  return new Intl.DateTimeFormat(undefined, {
    month: 'short',
    day: 'numeric',
    year: 'numeric',
  }).format(parsed)
}

/** A stats group's movement as the shared `StatChangeLine` renders it — signed money, the
 * percentage chip and the direction, through the same `lib/valueChange` seam the collection's
 * value-change lines use, so the two surfaces word a movement identically. */
export function statsChange(
  stats: TrendStats,
  formatUsd: (raw: string | null | undefined) => string | null,
  window: TrendWindow,
  asOf: string | null,
): StatChange | null {
  const text = formatSignedMoney(stats.change_usd, formatUsd)
  if (text == null) return null
  return {
    text,
    pctText: formatSignedPct(stats.change_pct),
    direction: changeDirection(stats.change_usd),
    window,
    asOf,
  }
}

/** The header's dating sentence for one series: what the figures compare, or `null` when
 * there's nothing to date (no history at all). A window the history doesn't reach says so
 * instead of naming a baseline. */
export function comparisonLine(series: {
  as_of: string | null
  baseline: string | null
}): string | null {
  if (!series.as_of) return null
  const asOf = formatTrendDate(series.as_of)
  if (!series.baseline) return `Prices as of ${asOf}.`
  return `Prices as of ${asOf}, compared with ${formatTrendDate(series.baseline)}.`
}

/** What one item of a series is called, agreeing with `n` ("1 printing", "2 products"). */
export function itemNoun(kind: TrendKind, n: number): string {
  const noun = kind === 'sealed' ? 'product' : 'printing'
  return n === 1 ? noun : `${noun}s`
}

const count = (n: number) => n.toLocaleString()

/** The total tile's coverage line — how many items the window-independent total sums and the
 * date it prices them on — or `null` with no history at all. */
export function totalLine(total: MarketTotal, kind: TrendKind): string | null {
  if (!total.as_of) return null
  return (
    `${count(total.priced)} ${itemNoun(kind, total.priced)} priced on ` +
    `${formatTrendDate(total.as_of)} · one copy of each`
  )
}

/** The fields of a series the summary words. `total` is `null` when the body lacks it. */
export interface TrendSummarySeries {
  as_of: string | null
  baseline: string | null
  market: TrendStats
  total: MarketTotal | null
}

/**
 * A series as the summary reads it. The one place a missing `total` is tolerated: the trends
 * URL is unchanged and publicly cached (browser + CDN, stale-while-revalidate), so right after
 * a deploy the page can receive a body cached from before `total` existed — read as `null`, the
 * page degrades to the compared-only view instead of throwing.
 */
export function summarySeries(series: {
  as_of: string | null
  baseline: string | null
  market: TrendStats
  total?: MarketTotal | null
}): TrendSummarySeries {
  return {
    as_of: series.as_of,
    baseline: series.baseline,
    market: series.market,
    total: series.total ?? null,
  }
}

/**
 * Why the compared value is not the total, in plain words with the series' own numbers: only
 * items priced on both dates (and not released after the baseline) are compared, so a longer
 * window covers fewer of them — which keeps the change like-for-like — while the total is the
 * same for every window. "X of the Y" only when the compared items are a subset of the total's:
 * on the `day` fallback (`as_of` trails the total's date) they are pairs of two earlier
 * captures, so the count stands alone and the note says why. `null` with no history, and for a
 * window the history doesn't reach — the compared tile's own empty state says that.
 */
export function comparedNote(series: TrendSummarySeries, kind: TrendKind): string | null {
  const { as_of: asOf, baseline, market, total } = series
  if (!asOf || !baseline) return null
  const latest = total?.as_of ?? null
  const from = formatTrendDate(baseline)
  const covers =
    total && latest === asOf && market.priced <= total.priced
      ? `${count(market.priced)} of the ${count(total.priced)} priced ${itemNoun(kind, 2)}`
      : `${count(market.priced)} ${itemNoun(kind, market.priced)}`
  let note =
    `Compared value covers ${covers}: only those priced on both ${from} and ` +
    `${formatTrendDate(asOf)}, and not released after ${from}, so its change is like-for-like. ` +
    `A longer window reaches fewer of them, so this figure changes with the window` +
    (latest ? `; the total market value doesn't.` : '.')
  if (latest && asOf !== latest) {
    note +=
      ` The latest prices (${formatTrendDate(latest)}) moved nothing, so this compares ` +
      `the capture before them.`
  }
  return note
}

/** The compared tile's baseline line: what the compared items were worth, and when. */
export function comparedFromLine(
  series: Pick<TrendSummarySeries, 'baseline' | 'market'>,
  formatUsd: (raw: string | null | undefined) => string | null,
): string | null {
  if (!series.baseline) return null
  const prev = formatUsd(series.market.total_prev)
  return prev ? `from ${prev} on ${formatTrendDate(series.baseline)}` : null
}
