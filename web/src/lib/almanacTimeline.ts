import type { AlmanacKeywordTrend, AlmanacTimeline, AlmanacYear } from '@/lib/api'
import {
  CHART_COLORS,
  COLOR_KEYS,
  colorBucket,
  type ColorKey,
  formatAverage,
  formatCount,
  formatShare,
  OTHER_COLOR,
  setTypeLabel,
  valuesOver,
  type YearSeries,
  yearSpan,
} from '@/lib/almanac'

// The timeline page's view model: the series each chart draws, the one-sentence takeaways
// under them, and the page's chart layout (`timelineCharts`).

// ---------- Chart series ----------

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

/** Each colour's non-land new cards per year, as raw counts — the chart's `share` kind
 * normalises each year to 100% itself and prints the count beside the share. A year with no
 * non-land new cards is a gap (null), never a column of zeros. */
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
        return total ? y.colors[key] : null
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
