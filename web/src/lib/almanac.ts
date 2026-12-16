import type {
  AlmanacColorCounts,
  AlmanacColorPie,
  AlmanacFunctionTags,
  AlmanacKeywordTrend,
  AlmanacMethod,
  AlmanacTimeline,
  AlmanacYear,
} from '@/lib/api'
import type { RouteLocationRaw } from 'vue-router'
import { bucketColor, bucketLabel } from '@/lib/holdingBreakdown'

// The catalog-statistics pages' pure half: the year axis and the chart series the timeline
// draws, the one-sentence takeaways under each chart, the records' wording and the colour-pie
// grid. Nothing here is reactive and nothing re-derives a figure the API already computed — a
// share is the only arithmetic, and an average the API answered `null` stays a gap, never 0.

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

/** Printings per year, split into first printings and reprints (a printing the provider flags
 * neither way is in neither — the tooltip's total is the stack). */
export function printingSeries(span: readonly number[], years: readonly AlmanacYear[]) {
  return [
    {
      key: 'new',
      label: 'First printings',
      color: CHART_COLORS[0],
      values: valuesOver(span, years, (y) => y.new_printings),
    },
    {
      key: 'reprint',
      label: 'Reprints',
      color: CHART_COLORS[1],
      values: valuesOver(span, years, (y) => y.reprint_printings),
    },
  ] satisfies YearSeries[]
}

/** Sets released per year by set type: the `cap` most-released types over every year in the
 * chart's validated colours, every other type folded into one neutral "Other". */
export function setTypeSeries(
  span: readonly number[],
  years: readonly AlmanacYear[],
  cap = 4,
): YearSeries[] {
  const totals = new Map<string, number>()
  for (const year of years)
    for (const entry of year.sets_by_type)
      totals.set(entry.set_type, (totals.get(entry.set_type) ?? 0) + entry.sets)
  const ranked = [...totals.entries()]
    .sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]))
    .map(([type]) => type)
  // Folding a single type into "Other" saves no colour; keep it named instead.
  const named = ranked.length <= cap + 1 ? ranked : ranked.slice(0, cap)
  const others = ranked.filter((type) => !named.includes(type))
  const series: YearSeries[] = named.map((type, i) => ({
    key: type,
    label: setTypeLabel(type),
    color: CHART_COLORS[i] ?? OTHER_COLOR,
    values: valuesOver(
      span,
      years,
      (y) => y.sets_by_type.find((e) => e.set_type === type)?.sets ?? 0,
    ),
  }))
  if (others.length)
    series.push({
      key: 'other',
      label: 'Other',
      color: OTHER_COLOR,
      values: valuesOver(span, years, (y) =>
        y.sets_by_type.filter((e) => others.includes(e.set_type)).reduce((n, e) => n + e.sets, 0),
      ),
    })
  return series
}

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

/** Each colour's share of a year's non-land new cards (a 100% stack); a year with none is a
 * gap. */
export function colorShareSeries(span: readonly number[], years: readonly AlmanacYear[]) {
  return COLOR_KEYS.map((key) => {
    const bucket = colorBucket(key)
    return {
      key,
      label: bucket.label,
      color: bucket.color,
      // The white and black swatches sit close to the light and the dark surface.
      outlined: key === 'white' || key === 'black',
      values: valuesOver(span, years, (y) => {
        const total = COLOR_KEYS.reduce((n, k) => n + y.colors[k], 0)
        return total ? y.colors[key] / total : null
      }),
    }
  }) satisfies YearSeries[]
}

/** The keyword trend lines: each keyword keeps the colour of its place in the API's list (the
 * first five charted), so switching one off never repaints the others. */
export function keywordSeries(
  span: readonly number[],
  trends: readonly AlmanacKeywordTrend[],
): YearSeries[] {
  return trends.slice(0, CHART_COLORS.length).map((trend, i) => {
    const byYear = new Map(trend.by_year.map((entry) => [entry.year, entry.cards]))
    return {
      key: trend.keyword,
      label: trend.keyword,
      color: CHART_COLORS[i]!,
      values: span.map((year) => byYear.get(year) ?? null),
    }
  })
}

// ---------- Takeaways ----------

/** The year with the largest value, ignoring a partial year (an unfinished year is never
 * "the peak" or "the latest" of a trend). Ties go to the earliest. */
export function peakYear(
  years: readonly AlmanacYear[],
  value: (year: AlmanacYear) => number,
  partialYear: number | null,
): { year: number; value: number } | null {
  let best: { year: number; value: number } | null = null
  for (const year of years) {
    if (year.year === partialYear) continue
    const v = value(year)
    if (v > 0 && (!best || v > best.value)) best = { year: year.year, value: v }
  }
  return best
}

/** The first and the last complete year with a value — the two ends a trend sentence compares
 * (the same point twice when only one complete year has one). */
export function trendEnds(
  years: readonly AlmanacYear[],
  value: (year: AlmanacYear) => number | null,
  partialYear: number | null,
): { from: { year: number; value: number }; to: { year: number; value: number } } | null {
  const points = years
    .filter((y) => y.year !== partialYear)
    .map((y) => ({ year: y.year, value: value(y) }))
    .filter((p): p is { year: number; value: number } => p.value != null)
  if (!points.length) return null
  return { from: points[0]!, to: points[points.length - 1]! }
}

/** "rose from 2.1 in 1993 to 3.4 in 2025" — the one wording every average's caption uses ("was
 * 3.4 in 2025" when there is only the one year to speak of). */
export function trendSentence(
  noun: string,
  ends: ReturnType<typeof trendEnds>,
  format: (value: number) => string = formatAverage,
): string | null {
  if (!ends) return null
  const { from, to } = ends
  if (from.year === to.year) return `${noun} was ${format(to.value)} in ${to.year}.`
  const verb = to.value > from.value ? 'rose' : to.value < from.value ? 'fell' : 'held'
  if (verb === 'held') return `${noun} held at ${format(to.value)} from ${from.year} to ${to.year}.`
  return `${noun} ${verb} from ${format(from.value)} in ${from.year} to ${format(to.value)} in ${to.year}.`
}

/** Each colour's share of every non-land new card over all years — the colour chart's caption
 * names the largest. */
export function overallColorLeader(
  years: readonly AlmanacYear[],
): { key: ColorKey; share: number } | null {
  const totals = COLOR_KEYS.map((key) => years.reduce((n, y) => n + y.colors[key], 0))
  const all = totals.reduce((a, b) => a + b, 0)
  if (!all) return null
  const index = totals.indexOf(Math.max(...totals))
  return { key: COLOR_KEYS[index]!, share: totals[index]! / all }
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

// ---------- Records ----------

const RECORD_COPY: Record<string, { title: string; blurb: string }> = {
  longest_name: { title: 'Longest name', blurb: 'The most characters in a card name.' },
  shortest_name: { title: 'Shortest name', blurb: 'The fewest characters in a card name.' },
  longest_rules_text: {
    title: 'Longest rules text',
    blurb: 'The most characters of rules text, every face and reminder text included.',
  },
  highest_mana_value: { title: 'Highest mana value', blurb: 'The most expensive cards to cast.' },
  most_colored_pips: {
    title: 'Most coloured pips',
    blurb: 'The most coloured mana symbols in a mana cost.',
  },
  biggest_power: { title: 'Biggest power', blurb: 'The hardest-hitting creatures.' },
  biggest_toughness: { title: 'Biggest toughness', blurb: 'The sturdiest creatures.' },
  most_keywords: { title: 'Most keywords', blurb: 'The most keyword abilities on one card.' },
  most_printings: { title: 'Most printings', blurb: 'The cards reprinted the most times.' },
  most_rulings: { title: 'Most rulings', blurb: 'The cards with the most official rulings.' },
  oldest_never_reprinted: {
    title: 'Oldest never reprinted',
    blurb: 'The earliest cards that have only ever had one printing.',
  },
}

/** A record's title and blurb; a key the page doesn't know yet reads as its humanised self. */
export function recordCopy(key: string): { title: string; blurb: string } {
  return RECORD_COPY[key] ?? { title: humanise(key), blurb: '' }
}

/** Why a record has no holders on this server — the honest absence, never a row of zeros. */
export function unavailableRecordNote(key: string): string {
  if (key === 'most_rulings') return "rulings haven't been imported on this server yet."
  return 'the catalog has nothing to rank for it yet.'
}

const UNIT_NOUNS: Record<string, [string, string]> = {
  characters: ['character', 'characters'],
  mana_value: ['mana value', 'mana value'],
  pips: ['pip', 'pips'],
  power: ['power', 'power'],
  toughness: ['toughness', 'toughness'],
  keywords: ['keyword', 'keywords'],
  printings: ['printing', 'printings'],
  rulings: ['ruling', 'rulings'],
}

/** A record value split for display: the figure, and the unit word under it (`43` +
 * `characters`, `16` + `mana value`, `1993-08-05` + `first printed`). */
export function recordValueParts(
  unit: string,
  value: number,
  detail: string | null,
): { figure: string; unit: string } {
  if (unit === 'year') return { figure: detail ?? String(value), unit: 'first printed' }
  const figure = DECIMAL.format(value)
  const nouns = UNIT_NOUNS[unit]
  const word = nouns ? (value === 1 ? nouns[0] : nouns[1]) : humanise(unit).toLowerCase()
  return { figure, unit: detail ? `${word} (${detail})` : word }
}

/** A record value in one line (`43 characters`) — the accessible wording of the same parts. */
export function formatRecordValue(unit: string, value: number, detail: string | null): string {
  const parts = recordValueParts(unit, value, detail)
  return `${parts.figure} ${parts.unit}`
}

// ---------- Colour pie ----------

/** How the colour-pie grid reads: `tag` — of this tag's cards, the share in each colour ("who
 * gets this effect"); `color` — of each colour's cards, the share carrying the tag ("how much of
 * this colour does it"). */
export type PieReading = 'tag' | 'color'

export const PIE_READINGS: readonly { value: PieReading; label: string }[] = [
  { value: 'tag', label: 'Who gets it' },
  { value: 'color', label: 'How much of each colour' },
]

export interface PieCell {
  key: ColorKey
  count: number
  /** The denominator the share is over (the tag's cards, or the colour's). */
  of: number
  share: number | null
}

export interface PieRow {
  slug: string
  label: string
  description: string | null
  cards: number
  cells: PieCell[]
}

/** The colour-pie grid for one reading: a row per tag, a cell per colour bucket. A share over
 * nothing (a colour with no cards) is `null` — never 0%. */
export function pieRows(pie: AlmanacColorPie, reading: PieReading): PieRow[] {
  return pie.tags.map((tag) => ({
    slug: tag.slug,
    label: humanise(tag.label),
    description: tag.description,
    cards: tag.cards,
    cells: COLOR_KEYS.map((key) => {
      const count = tag.counts[key]
      const of =
        reading === 'tag' ? COLOR_KEYS.reduce((n, k) => n + tag.counts[k], 0) : pie.totals[key]
      return { key, count, of, share: of ? count / of : null }
    }),
  }))
}

/** The cell's accessible wording: the share and the counts behind it. */
export function pieCellLabel(row: PieRow, cell: PieCell, reading: PieReading): string {
  const colour = colorBucket(cell.key).label
  if (cell.share == null) return `${row.label}, ${colour}: no ${colour.toLowerCase()} cards`
  const counts = `${formatCount(cell.count)} of ${formatCount(cell.of)}`
  return reading === 'tag'
    ? `${row.label}: ${formatShare(cell.share)} are ${colour.toLowerCase()} (${counts} cards)`
    : `${colour}: ${formatShare(cell.share)} of its cards are ${row.label.toLowerCase()} (${counts})`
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

// ---------- The timeline page's charts ----------

/** One chart of the timeline page, everything its card needs. */
export interface TimelineChart {
  key: string
  title: string
  caption: string | null
  kind: 'stack' | 'share' | 'line'
  series: YearSeries[]
  format: (value: number) => string
  note?: string | null
  toggleable?: boolean
}

function sum(years: readonly AlmanacYear[], value: (year: AlmanacYear) => number): number {
  return years.reduce((n, y) => n + value(y), 0)
}

/** The timeline page's charts, in page order — a chart with nothing to draw (no keywords at
 * all) is left out rather than drawn empty. */
export function timelineCharts(timeline: AlmanacTimeline): TimelineChart[] {
  const { years, partial_year: partial } = timeline
  const span = yearSpan(years)
  const charts: TimelineChart[] = []

  const printings = sum(years, (y) => y.printings)
  const reprints = sum(years, (y) => y.reprint_printings)
  const printPeak = peakYear(years, (y) => y.printings, partial)
  charts.push({
    key: 'printings',
    title: 'Cards printed per year',
    caption: printPeak
      ? `${printPeak.year} printed the most: ${formatCount(printPeak.value)} printings. ` +
        `Across every year, ${formatShare(printings ? reprints / printings : null)} of printings ` +
        'were reprints.'
      : null,
    kind: 'stack',
    series: printingSeries(span, years),
    format: formatCount,
  })

  const cardPeak = peakYear(years, (y) => y.new_cards, partial)
  charts.push({
    key: 'new-cards',
    title: 'New cards per year',
    caption: cardPeak
      ? `${cardPeak.year} brought the most new cards: ${formatCount(cardPeak.value)}.`
      : null,
    kind: 'stack',
    series: [
      {
        key: 'new_cards',
        label: 'New cards',
        color: CHART_COLORS[0],
        values: valuesOver(span, years, (y) => y.new_cards),
      },
    ],
    format: formatCount,
  })

  const setPeak = peakYear(years, (y) => y.sets_released, partial)
  charts.push({
    key: 'sets',
    title: 'Sets released per year',
    caption: setPeak
      ? `${setPeak.year} released the most sets: ${formatCount(setPeak.value)}.`
      : null,
    kind: 'stack',
    series: setTypeSeries(span, years),
    format: formatCount,
  })

  charts.push({
    key: 'mana-value',
    title: 'Average mana value',
    caption: trendSentence(
      'The average new card’s mana value',
      trendEnds(years, (y) => y.avg_mana_value, partial),
    ),
    kind: 'line',
    series: [
      {
        key: 'avg_mana_value',
        label: 'Average mana value',
        color: CHART_COLORS[0],
        values: valuesOver(span, years, (y) => y.avg_mana_value),
      },
    ],
    format: formatAverage,
    note: 'Non-land new cards.',
  })

  const leader = overallColorLeader(years)
  charts.push({
    key: 'colors',
    title: 'Colour share of new cards',
    caption: leader
      ? `Across every year, ${colorBucket(leader.key).label.toLowerCase()} is the most common ` +
        `colour among new non-land cards (${formatShare(leader.share)}).`
      : null,
    kind: 'share',
    series: colorShareSeries(span, years),
    format: formatCount,
  })

  const creatures = sum(years, (y) => y.creatures_averaged)
  const power = trendEnds(years, (y) => y.avg_power, partial)
  const toughness = trendEnds(years, (y) => y.avg_toughness, partial)
  charts.push({
    key: 'creatures',
    title: 'Creature size',
    caption:
      power && toughness && power.from.year === power.to.year
        ? `The average new creature in ${power.to.year} was ${formatAverage(power.to.value)}/` +
          `${formatAverage(toughness.to.value)}.`
        : power && toughness
          ? `The average new creature went from ${formatAverage(power.from.value)}/` +
            `${formatAverage(toughness.from.value)} in ${power.from.year} to ` +
            `${formatAverage(power.to.value)}/${formatAverage(toughness.to.value)} in ${power.to.year}.`
          : null,
    kind: 'line',
    series: [
      {
        key: 'power',
        label: 'Power',
        color: CHART_COLORS[0],
        values: valuesOver(span, years, (y) => y.avg_power),
      },
      {
        key: 'toughness',
        label: 'Toughness',
        color: CHART_COLORS[1],
        values: valuesOver(span, years, (y) => y.avg_toughness),
      },
    ],
    format: formatAverage,
    note: `Averaged over ${formatCount(creatures)} ${creatures === 1 ? 'creature' : 'creatures'} with a numeric power and toughness.`,
  })

  charts.push({
    key: 'rules-text',
    title: 'Rules text length',
    caption: trendSentence(
      'The average new card’s rules text',
      trendEnds(years, (y) => y.avg_rules_text_chars, partial),
      (v) => `${formatCount(Math.round(v))} characters`,
    ),
    kind: 'line',
    series: [
      {
        key: 'avg_rules_text_chars',
        label: 'Characters',
        color: CHART_COLORS[0],
        values: valuesOver(span, years, (y) => y.avg_rules_text_chars),
      },
    ],
    format: (v) => formatCount(Math.round(v)),
    note: 'Every face, reminder text included.',
  })

  charts.push({
    key: 'keywords',
    title: 'Keywords per card',
    caption: trendSentence(
      'Keyword abilities per new card',
      trendEnds(years, (y) => y.avg_keywords, partial),
    ),
    kind: 'line',
    series: [
      {
        key: 'avg_keywords',
        label: 'Keywords per card',
        color: CHART_COLORS[0],
        values: valuesOver(span, years, (y) => y.avg_keywords),
      },
    ],
    format: formatAverage,
  })

  const trends = keywordSeries(span, timeline.keyword_trends)
  if (trends.length)
    charts.push({
      key: 'keyword-trends',
      title: 'Keywords over time',
      caption:
        `New cards per year carrying the ${trends.length === 1 ? 'most common keyword' : `${trends.length} most common keywords`}. ` +
        'Tap a keyword to hide it.',
      kind: 'line',
      series: trends,
      format: formatCount,
      toggleable: true,
    })

  return charts
}

// ---------- The function-tags page ----------

/** "4,612 function tags · 87% of cards carry at least one" — the page's headline. */
export function functionTagHeadline(tags: AlmanacFunctionTags): string {
  const share = tags.cards ? tags.tagged_cards / tags.cards : null
  return (
    `${formatCount(tags.total_tags)} function ${tags.total_tags === 1 ? 'tag' : 'tags'} · ` +
    `${formatShare(share)} of cards carry at least one`
  )
}

/** Each top tag's share of a year's new cards, one value per year of `span` (a year with no
 * new cards is a gap). */
export function tagShareSeries(
  span: readonly number[],
  tags: AlmanacFunctionTags,
): { key: string; label: string; values: (number | null)[] }[] {
  return tags.trends.map((trend) => {
    const byYear = new Map(trend.by_year.map((entry) => [entry.year, entry.share]))
    return {
      key: trend.slug,
      label: humanise(trend.label),
      values: span.map((year) => byYear.get(year) ?? null),
    }
  })
}

/** The span of the function-tag years (every year from the first to the last with new cards). */
export function tagYearSpan(tags: AlmanacFunctionTags): number[] {
  if (!tags.years.length) return []
  const first = tags.years[0]!.year
  const last = tags.years[tags.years.length - 1]!.year
  return Array.from({ length: last - first + 1 }, (_, i) => first + i)
}

/** The first and last complete years with new cards — the two ends the trend takeaway
 * compares (`null` without one). */
function tagTrendEnds(tags: AlmanacFunctionTags): { first: number; last: number } | null {
  const complete = tags.years.filter((y) => y.year !== tags.partial_year && y.cards > 0)
  if (!complete.length) return null
  return { first: complete[0]!.year, last: complete[complete.length - 1]!.year }
}

function tagShareIn(tags: AlmanacFunctionTags, slug: string, year: number): number {
  return tags.trends.find((t) => t.slug === slug)?.by_year.find((e) => e.year === year)?.share ?? 0
}

/** The top tag whose share of new cards moved most between the first and the last complete
 * year (`null` with fewer than two such years, or when nothing moved). */
export function biggestTagMove(
  tags: AlmanacFunctionTags,
): { slug: string; label: string; first: number; last: number; from: number; to: number } | null {
  const ends = tagTrendEnds(tags)
  if (!ends || ends.first === ends.last) return null
  let best: ReturnType<typeof biggestTagMove> = null
  for (const trend of tags.trends) {
    const from = tagShareIn(tags, trend.slug, ends.first)
    const to = tagShareIn(tags, trend.slug, ends.last)
    if (to !== from && (!best || Math.abs(to - from) > Math.abs(best.to - best.from)))
      best = { slug: trend.slug, label: humanise(trend.label).toLowerCase(), ...ends, from, to }
  }
  return best
}

/** The trend chart's takeaway: which top tag's share of new cards moved most between the
 * first and the last complete year with new cards — or, with one complete year, the most
 * common tag's share that year. Never claims more than the data shows. */
export function tagTrendCaption(tags: AlmanacFunctionTags): string | null {
  const ends = tagTrendEnds(tags)
  if (!ends || !tags.trends.length) return null
  if (ends.first === ends.last) {
    const top = tags.trends[0]!
    return (
      `In ${ends.last}, ${humanise(top.label).toLowerCase()} was on ` +
      `${formatShare(tagShareIn(tags, top.slug, ends.last))} of new cards.`
    )
  }
  const move = biggestTagMove(tags)
  if (!move)
    return `The top tags' shares of new cards held steady from ${ends.first} to ${ends.last}.`
  return (
    `Of the top tags, ${move.label} moved most from ${move.first} to ${move.last}: it ` +
    `${move.to > move.from ? 'grew' : 'fell'} from ${formatShare(move.from)} to ` +
    `${formatShare(move.to)} of new cards.`
  )
}

/** The rarity or card-type grid: a column per bucket, a row per top tag, each cell the share of
 * the bucket's cards carrying the tag. */
export function tagBucketGrid(
  tags: AlmanacFunctionTags,
  facet: 'rarity' | 'type',
  link: (slug: string) => RouteLocationRaw,
): { columns: HeatColumn[]; rows: HeatRow[]; footer: { label: string; cells: string[] } } {
  const buckets = facet === 'rarity' ? tags.rarities : tags.types
  const label = (key: string) => bucketLabel(facet === 'rarity' ? 'rarity' : 'card_type', key)
  const columns: HeatColumn[] = buckets.map((bucket) => ({
    key: bucket.key,
    label: label(bucket.key),
    ...(facet === 'rarity' ? { swatch: bucketColor('rarity', bucket.key) } : {}),
  }))
  const rows: HeatRow[] = tags.trends.map((trend) => {
    const shares = facet === 'rarity' ? trend.by_rarity : trend.by_type
    const name = humanise(trend.label)
    return {
      key: trend.slug,
      label: name,
      sublabel: `${formatCount(trend.cards)} ${trend.cards === 1 ? 'card' : 'cards'}`,
      to: link(trend.slug),
      cells: buckets.map((bucket, i) => {
        const entry = shares[i]
        const count = entry?.cards ?? 0
        const share = bucket.cards ? (entry?.share ?? 0) : null
        return {
          key: bucket.key,
          count,
          share,
          label:
            share == null
              ? `${name}, ${label(bucket.key)}: no ${label(bucket.key).toLowerCase()} cards`
              : `${name}: ${formatShare(share)} of ${label(bucket.key).toLowerCase()} cards ` +
                `(${formatCount(count)} of ${formatCount(bucket.cards)})`,
        }
      }),
    }
  })
  return {
    columns,
    rows,
    footer: { label: 'Cards', cells: buckets.map((bucket) => formatCount(bucket.cards)) },
  }
}
