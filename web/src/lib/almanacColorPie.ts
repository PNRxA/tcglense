import type { AlmanacColorPie } from '@/lib/api'
import {
  COLOR_KEYS,
  colorBucket,
  type ColorKey,
  formatCount,
  formatShare,
  humanise,
} from '@/lib/almanac'

// The colour-pie page's grid: a row per curated tag, a cell per colour bucket, read two ways.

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
