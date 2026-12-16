import type { AlmanacColorCounts, AlmanacMethod, AlmanacYear } from '@/lib/api'
import type { RouteLocationRaw } from 'vue-router'
import { bucketColor, bucketLabel } from '@/lib/holdingBreakdown'

// The catalog-statistics pages' shared pure half: the vocabulary every page words its figures
// with (counts, averages, shares, the chart tokens, the colour buckets, set types), the year axis
// the charts draw on, the "how this is counted" footnote and the share-heatmap shapes. Each
// page's own view model sits beside it — `almanacTimeline.ts`, `almanacRecords.ts`,
// `almanacColorPie.ts`, `almanacFunctionTags.ts`. Nothing here is reactive and nothing
// re-derives a figure the API already computed — a share is the only arithmetic, and an average
// the API answered `null` stays a gap, never 0.

// ---------- Shared vocabulary ----------

/** Capitalise and de-snake a server key (`draft_innovation` → `Draft innovation`), so a key
 * the page has no wording for still reads as words. */
export function humanise(key: string): string {
  const words = key.replace(/[_-]+/g, ' ').trim()
  return words ? words.charAt(0).toUpperCase() + words.slice(1) : key
}

const NUMBER = new Intl.NumberFormat('en-US')
const DECIMAL = new Intl.NumberFormat('en-US', { maximumFractionDigits: 2 })

/** A whole count with grouping (`12,345`). */
export function formatCount(value: number): string {
  return NUMBER.format(value)
}

/** An average to at most two decimals, or an em dash when there was nothing to average. */
export function formatAverage(value: number | null | undefined): string {
  return value == null ? '—' : DECIMAL.format(value)
}

/** A 0–1 share as a whole percent (`0.257` → `26%`); a share under 1% but above 0 reads `<1%`,
 * so a real sliver is never printed as nothing. */
export function formatShare(share: number | null | undefined): string {
  if (share == null) return '—'
  if (share > 0 && share < 0.005) return '<1%'
  return `${Math.round(share * 100)}%`
}

/** The design system's chart tokens, in their validated order — a series takes its slot by its
 * fixed place in a list, never by rank, so a filter never repaints the survivors. */
export const CHART_COLORS = [
  'var(--chart-1)',
  'var(--chart-2)',
  'var(--chart-3)',
  'var(--chart-4)',
  'var(--chart-5)',
] as const

/** The neutral every "Other" bucket takes. */
export const OTHER_COLOR = 'var(--muted-foreground)'

/** The seven colour buckets, in the server's order. */
export const COLOR_KEYS = [
  'white',
  'blue',
  'black',
  'red',
  'green',
  'multicolor',
  'colorless',
] as const satisfies readonly (keyof AlmanacColorCounts)[]

export type ColorKey = (typeof COLOR_KEYS)[number]

const COLOR_SHORT: Record<ColorKey, string> = {
  white: 'W',
  blue: 'U',
  black: 'B',
  red: 'R',
  green: 'G',
  multicolor: 'M',
  colorless: 'C',
}

/** A colour bucket's wording, one-letter code and swatch — the holdings breakdown's own, so
 * "Multicolour" and its gold read the same on every surface. */
export function colorBucket(key: ColorKey): { label: string; short: string; color: string } {
  return {
    label: bucketLabel('color', key),
    short: COLOR_SHORT[key],
    color: bucketColor('color', key),
  }
}

// ---------- The year axis ----------

/** Every calendar year from the first to the last the API answered, gaps included: a year the
 * API left out has no data (not zero), so it keeps its place on the axis and draws nothing. */
export function yearSpan(years: readonly AlmanacYear[]): number[] {
  if (!years.length) return []
  const first = years[0]!.year
  const last = years[years.length - 1]!.year
  return Array.from({ length: last - first + 1 }, (_, i) => first + i)
}

/** One value per year of `span`, read off the year's row — `null` for a year with no row or
 * an accessor that answers `null`. */
export function valuesOver(
  span: readonly number[],
  years: readonly AlmanacYear[],
  value: (year: AlmanacYear) => number | null,
): (number | null)[] {
  const byYear = new Map(years.map((y) => [y.year, y]))
  return span.map((year) => {
    const row = byYear.get(year)
    return row ? value(row) : null
  })
}

/** The x-axis labels to print: every year while they fit, else every 2nd / 5th / 10th year
 * (on round years), always within `maxLabels`. */
export function yearTicks(span: readonly number[], maxLabels: number): number[] {
  if (span.length <= Math.max(1, maxLabels)) return [...span]
  for (const step of [2, 5, 10, 20, 50]) {
    const ticks = span.filter((year) => year % step === 0)
    if (ticks.length <= maxLabels && ticks.length > 0) return ticks
  }
  return [span[0]!]
}

/** A round axis maximum at or above `max` (1, 2, 2.5, 5 × 10ⁿ), and the ticks from 0 to it. */
export function niceScale(max: number, count = 4): { max: number; ticks: number[] } {
  if (!(max > 0)) return { max: 1, ticks: [0, 1] }
  const raw = max / count
  const magnitude = 10 ** Math.floor(Math.log10(raw))
  const step = [1, 2, 2.5, 5, 10].map((m) => m * magnitude).find((s) => s >= raw)!
  const top = Math.ceil(max / step) * step
  const ticks: number[] = []
  for (let t = 0; t <= top + step / 2; t += step) ticks.push(Number(t.toPrecision(12)))
  return { max: top, ticks }
}

// ---------- Chart series ----------

/** One series of a year chart: its identity, its swatch and a value per year of the span. */
export interface YearSeries {
  key: string
  label: string
  color: string
  values: (number | null)[]
  /** Draw a hairline around each mark — for a swatch (white mana) too pale for the surface. */
  outlined?: boolean
}

// ---------- Set types ----------

const SET_TYPE_LABELS: Record<string, string> = {
  core: 'Core set',
  expansion: 'Expansion',
  masters: 'Masters',
  draft_innovation: 'Draft innovation',
  commander: 'Commander',
  funny: 'Un-set',
  starter: 'Starter',
  duel_deck: 'Duel deck',
  from_the_vault: 'From the Vault',
  premium_deck: 'Premium deck',
  box: 'Box set',
  promo: 'Promo',
  planechase: 'Planechase',
  archenemy: 'Archenemy',
  arsenal: 'Arsenal',
  spellbook: 'Spellbook',
  alchemy: 'Alchemy',
  treasure_chest: 'Treasure chest',
  vanguard: 'Vanguard',
  unknown: 'Unknown type',
}

/** A provider set type's wording, humanised when the page has none. */
export function setTypeLabel(type: string): string {
  return SET_TYPE_LABELS[type] ?? humanise(type)
}

// ---------- How this is counted ----------

/** The method footnote, worded from the payload: what one unit is and everything left out. */
export function methodNotes(method: AlmanacMethod): { units: string[]; excluded: string[] } {
  const units = [
    `${formatCount(method.printings)} printings — every eligible English paper printing, counted ` +
      'in the year it was released.',
    `${formatCount(method.cards)} distinct cards — each counted once, in the year of its first ` +
      'printing, so a reprint never dilutes a later year.',
  ]
  const ex = method.excluded
  const excluded: string[] = []
  const add = (count: number, text: string) => excluded.push(`${text} (${formatCount(count)})`)
  add(ex.folded_variants, 'foil-★ variants, folded onto their base printing')
  add(ex.digital, 'digital-only printings')
  add(ex.non_english, 'non-English printings')
  add(
    ex.layout,
    `non-game layouts${method.excluded_layouts.length ? `: ${method.excluded_layouts.map(humanise).join(', ').toLowerCase()}` : ''}`,
  )
  add(
    ex.set_type,
    `set types${method.excluded_set_types.length ? `: ${method.excluded_set_types.map(setTypeLabel).join(', ').toLowerCase()}` : ''}`,
  )
  add(ex.undated, 'printings with no release date')
  add(
    ex.future,
    method.as_of ? `printings not yet released on ${method.as_of}` : 'printings not yet released',
  )
  return { units, excluded }
}

/** The two rules the per-card figures add on top of the method: the joke sets count as
 * printings only, and lands sit out the mana and colour figures. */
export function designNote(method: AlmanacMethod): string {
  const joke = method.design_excluded_set_types.map(setTypeLabel).join(', ').toLowerCase()
  return (
    (joke
      ? `Printings in ${joke} sets count as printings but are left out of every per-card ` +
        'figure, the records and the colour pie. '
      : '') + 'Lands are left out of mana value, colour share and the colour pie.'
  )
}

// ---------- Share heatmaps (`HeatGrid`) ----------

/** One bucket column of a share heatmap. */
export interface HeatColumn {
  key: string
  label: string
  /** A short heading (`W`) — the full label then goes to assistive tech and the title. */
  short?: string
  /** A swatch dot before the heading. */
  swatch?: string
  /** Ring the swatch — for one too pale for the surface. */
  outlined?: boolean
}

/** One cell of a share heatmap. */
export interface HeatCell {
  key: string
  count: number
  share: number | null
  /** The cell's accessible wording (the share and the counts behind it). */
  label: string
}

/** One row of a share heatmap: an item and its share in each column's bucket. */
export interface HeatRow {
  key: string
  label: string
  sublabel?: string
  title?: string | null
  to?: RouteLocationRaw
  cells: HeatCell[]
}
