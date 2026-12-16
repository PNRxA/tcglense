import type { RouteLocationRaw } from 'vue-router'
import type { AlmanacFunctionTags } from '@/lib/api'
import { bucketColor, bucketLabel } from '@/lib/holdingBreakdown'
import { formatCount, formatShare, type HeatColumn, type HeatRow, humanise } from '@/lib/almanac'

// The function-tags page's view model: its headline, the top tags' trend series and takeaway,
// and the rarity / card-type grids.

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
