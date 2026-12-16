import type {
  PreconCatalogStats,
  PreconColorIdentityCount,
  PreconTypeRef,
  PreconValueStats,
  PreconYearStats,
} from '@/lib/api'
import { colorLettersToText } from '@/lib/mana'

// The precon catalog stats page's pure shaping (`GET /api/games/{game}/stats/precons`): the
// summary facts, the per-year stacked bars, the colour-identity grid and the value-coverage
// wording. Every figure is the API's own — nothing here re-counts a deck — and every unknown
// the API reports (an undated deck, an identity it could not read, a deck it could not compare
// against MSRP) is kept as its own labelled bucket, never folded into a zero.

/** The validated categorical chart tokens, **in token order** (design-system.md: the palette is
 * CVD-checked as a sequence, so series take the tokens in this order and never reshuffled). */
export const CHART_COLORS = [
  'var(--chart-1)',
  'var(--chart-2)',
  'var(--chart-3)',
  'var(--chart-4)',
  'var(--chart-5)',
] as const

/** The neutral the "Other" fold paints with — not a categorical hue, so it never reads as one
 * more deck type. Full-strength muted foreground (as `holdingBreakdown.ts` paints its neutral),
 * so the bar keeps ≥ 3:1 against the card in both themes. */
export const OTHER_COLOR = 'var(--muted-foreground)'

/** The key of the folded "Other" series (never a real deck type: upstream types have no `__`). */
export const OTHER_KEY = '__other'

export interface TypeSeries {
  key: string
  label: string
  color: string
  /** Decks of this type (or, for Other, of every folded type) over the whole catalog. */
  count: number
}

/**
 * The deck types the per-year chart draws, most decks first: every type when they fit the
 * palette, else the top `palette − 1` and one neutral "Other" folding the rest — so no type is
 * dropped from the bars, only from the legend's names.
 */
export function typeSeries(byType: readonly PreconTypeRef[]): TypeSeries[] {
  const fits = byType.length <= CHART_COLORS.length
  const named = fits ? byType : byType.slice(0, CHART_COLORS.length - 1)
  const series: TypeSeries[] = named.map((ref, index) => ({
    key: ref.type,
    label: ref.type,
    color: CHART_COLORS[index]!,
    count: ref.count,
  }))
  if (!fits) {
    const rest = byType.slice(CHART_COLORS.length - 1)
    series.push({
      key: OTHER_KEY,
      label: `Other (${rest.length} types)`,
      color: OTHER_COLOR,
      count: rest.reduce((sum, ref) => sum + ref.count, 0),
    })
  }
  return series
}

export interface YearSegment {
  key: string
  label: string
  color: string
  count: number
}

export interface YearRow {
  key: string
  /** The year, or "Undated" for the decks with no release date (`year: null`). */
  label: string
  deckCount: number
  /** One segment per drawn series with decks this year, in series order. */
  segments: YearSegment[]
  /** The bar's length as a percentage of the busiest year. */
  widthPct: number
  priced: number
  medianValueUsd: string | null
}

/** One row per release year (the API's order: oldest first, undated last), each split into the
 * drawn series — a type outside them lands in Other. */
export function yearRows(
  byYear: readonly PreconYearStats[],
  series: readonly TypeSeries[],
): YearRow[] {
  const busiest = Math.max(1, ...byYear.map((row) => row.deck_count))
  const named = new Set(series.map((s) => s.key))
  return byYear.map((row) => {
    const counts = new Map<string, number>()
    for (const ref of row.by_type) {
      const key = named.has(ref.type) ? ref.type : OTHER_KEY
      counts.set(key, (counts.get(key) ?? 0) + ref.count)
    }
    const segments = series
      .filter((s) => (counts.get(s.key) ?? 0) > 0)
      .map((s) => ({ key: s.key, label: s.label, color: s.color, count: counts.get(s.key)! }))
    return {
      key: row.year == null ? 'undated' : String(row.year),
      label: row.year == null ? 'Undated' : String(row.year),
      deckCount: row.deck_count,
      segments,
      widthPct: (row.deck_count / busiest) * 100,
      priced: row.priced,
      medianValueUsd: row.median_value_usd,
    }
  })
}

/** "Commander Deck 3, Jumpstart 1" — a year's split in words (the bar's accessible text). */
export function segmentsText(segments: readonly YearSegment[]): string {
  return segments.map((s) => `${s.label} ${s.count}`).join(', ')
}

export interface SummaryFacts {
  decks: number
  /** "2019–2024", "2024", or null when no deck is dated. */
  years: string | null
  /** Distinct release years with decks. */
  yearCount: number
  undated: number
  types: number
  compared: number
}

export function summaryFacts(stats: PreconCatalogStats): SummaryFacts {
  const dated = stats.by_year.filter((row) => row.year != null).map((row) => row.year as number)
  const first = dated.length ? Math.min(...dated) : null
  const last = dated.length ? Math.max(...dated) : null
  return {
    decks: stats.deck_count,
    years: first == null ? null : first === last ? String(first) : `${first}–${last}`,
    yearCount: dated.length,
    undated: stats.by_year.find((row) => row.year == null)?.deck_count ?? 0,
    types: stats.by_type.length,
    compared: stats.value.compared,
  }
}

const COLOUR_NAMES: Readonly<Record<string, string>> = {
  W: 'White',
  U: 'Blue',
  B: 'Black',
  R: 'Red',
  G: 'Green',
}

// The community names for each two- and three-colour pair (guilds, shards, wedges), keyed in
// WUBRG order — the order the API sends identities in.
const IDENTITY_NAMES: Readonly<Record<string, string>> = {
  WU: 'Azorius',
  UB: 'Dimir',
  BR: 'Rakdos',
  RG: 'Gruul',
  WG: 'Selesnya',
  WB: 'Orzhov',
  UR: 'Izzet',
  BG: 'Golgari',
  WR: 'Boros',
  UG: 'Simic',
  WUG: 'Bant',
  WUB: 'Esper',
  UBR: 'Grixis',
  BRG: 'Jund',
  WRG: 'Naya',
  WBG: 'Abzan',
  WUR: 'Jeskai',
  UBG: 'Sultai',
  WBR: 'Mardu',
  URG: 'Temur',
}

const WUBRG = ['W', 'U', 'B', 'R', 'G']

/** A short name for a colour identity: "Colourless", "White", "Azorius", "Esper", "No green",
 * "Five-colour". */
export function identityName(letters: readonly string[]): string {
  if (letters.length === 0) return 'Colourless'
  if (letters.length === 1) return COLOUR_NAMES[letters[0]!] ?? letters[0]!
  if (letters.length === 4) {
    const missing = WUBRG.find((letter) => !letters.includes(letter))
    return missing ? `No ${COLOUR_NAMES[missing]!.toLowerCase()}` : letters.join('')
  }
  if (letters.length === 5) return 'Five-colour'
  return IDENTITY_NAMES[letters.join('')] ?? letters.join('')
}

/** "white, blue" / "colourless" — the pips' framing for a screen reader. */
export function identityColours(letters: readonly string[]): string {
  if (letters.length === 0) return 'colourless'
  return letters.map((letter) => (COLOUR_NAMES[letter] ?? letter).toLowerCase()).join(', ')
}

export interface IdentityTile {
  key: string
  manaText: string
  name: string
  colours: string
  count: number
  /** The count as a percentage of the most-served identity's (0 for an empty one). */
  barPct: number
}

export interface IdentityGroup {
  size: number
  label: string
  tiles: IdentityTile[]
  /** Decks across the group's identities. */
  total: number
}

const GROUP_LABELS = [
  'Colourless',
  'Mono-colour',
  'Two-colour',
  'Three-colour',
  'Four-colour',
  'Five-colour',
]

/** The 32 identities grouped by how many colours they have (the API's own order within each
 * group), zero-count identities kept so the gaps show. */
export function identityGroups(rows: readonly PreconColorIdentityCount[]): IdentityGroup[] {
  const most = Math.max(1, ...rows.map((row) => row.count))
  const groups: IdentityGroup[] = GROUP_LABELS.map((label, size) => ({
    size,
    label,
    tiles: [],
    total: 0,
  }))
  for (const row of rows) {
    const group = groups[row.color_identity.length]
    if (!group) continue
    group.tiles.push({
      key: row.color_identity.join('') || 'C',
      manaText: row.color_identity.length ? colorLettersToText(row.color_identity) : '{C}',
      name: identityName(row.color_identity),
      colours: identityColours(row.color_identity),
      count: row.count,
      barPct: (row.count / most) * 100,
    })
    group.total += row.count
  }
  return groups.filter((group) => group.tiles.length > 0)
}

export interface IdentityHighlights {
  /** The most-served identities' names (ties all named), empty when no deck has one. */
  top: string[]
  topCount: number
  /** Identities no deck carries yet. */
  empty: number
  identities: number
}

export function identityHighlights(rows: readonly PreconColorIdentityCount[]): IdentityHighlights {
  const topCount = Math.max(0, ...rows.map((row) => row.count))
  return {
    top:
      topCount > 0
        ? rows.filter((row) => row.count === topCount).map((r) => identityName(r.color_identity))
        : [],
    topCount,
    empty: rows.filter((row) => row.count === 0).length,
    identities: rows.length,
  }
}

/** "60%" from a 0–1 share. */
export function sharePct(share: number): string {
  return `${Math.round(share * 100)}%`
}

/** "1.29×" from a value / MSRP ratio. */
export function ratioText(ratio: number): string {
  return `${ratio.toFixed(2)}×`
}

export interface CoverageBucket {
  key: 'no_product' | 'shared_product' | 'no_msrp' | 'unpriced'
  label: string
  count: number
}

/** The decks the MSRP comparison could not place, every bucket kept (a zero bucket says
 * "none", it is not hidden), in the order the API judges them. */
export function coverageBuckets(value: PreconValueStats): CoverageBucket[] {
  return [
    { key: 'no_product', label: 'with no linked sealed product', count: value.no_product },
    {
      key: 'shared_product',
      label: 'sold in a multi-deck product',
      count: value.shared_product,
    },
    { key: 'no_msrp', label: 'with no MSRP on record', count: value.no_msrp },
    { key: 'unpriced', label: 'with no priced cards', count: value.unpriced },
  ]
}

/** "2 of 5 decks can be compared" — the comparison's reach, said before any of its figures. */
export function coverageLine(value: PreconValueStats, deckCount: number): string {
  const noun = deckCount === 1 ? 'deck' : 'decks'
  return `${value.compared.toLocaleString()} of ${deckCount.toLocaleString()} ${noun} can be compared`
}

/** How many decks a valuable card ships in beyond the (at most three) it names. */
export function moreDecks(card: { precon_count: number; precons: readonly unknown[] }): number {
  return Math.max(0, card.precon_count - card.precons.length)
}
