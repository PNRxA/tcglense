import type { SetCost, SetReprints, SetStatBucket, SetStats } from '@/lib/api'
import { bucketColor, bucketEdge, bucketLabel } from '@/lib/holdingBreakdown'
import { setExactArtist } from '@/lib/searchBuilder'

// The set page's stats panel (`GET …/sets/{code}/stats`): how each stat's buckets read, what
// colour their bars take, which sections a set has anything to say in, and the search links
// the keyword and artist lists hand to the set's own grid. Pure functions over the server's
// response — the counts are the server's; only the wording and the shares are decided here.
//
// Every share names its denominator: colour, curve, type, keyword and new-vs-reprint figures
// are over the set's distinct **cards**, rarity, artist and cost figures over its
// **printings** (the API's own split, `handlers/catalog/set_stats`).

/** One bar the panel draws: the bucket dressed with its wording, its share of the stat's
 * denominator (0–1) and its fill — a design-token class, or (for the colour stat only) the
 * mana-token swatch and hairline edge the holdings breakdown draws (`lib/holdingBreakdown.ts`). */
export interface StatBar {
  key: string
  label: string
  count: number
  share: number
  fillClass: string
  fillColor: string | null
  /** The hairline around a mana swatch (`bucketEdge`), or null. */
  fillEdge: string | null
}

/** The stats whose buckets the panel draws as labelled bars. */
export type BarStat = 'color' | 'rarity' | 'card_type'

/** Rarity bars take the rarity tokens; common stays the muted ink, anything else the accent. */
const RARITY_FILL: Record<string, string> = {
  common: 'bg-muted-foreground',
  uncommon: 'bg-rarity-uncommon',
  rare: 'bg-rarity-rare',
  mythic: 'bg-rarity-mythic',
}

/** `land` is the one colour key the holdings breakdown doesn't have. */
function colorLabel(key: string): string {
  return key === 'land' ? 'Land' : bucketLabel('color', key)
}

/** The wording for one bucket key of a stat. */
export function statLabel(stat: BarStat, key: string): string {
  switch (stat) {
    case 'color':
      return colorLabel(key)
    case 'rarity':
      return bucketLabel('rarity', key)
    case 'card_type':
      return key
  }
}

function fill(stat: BarStat, key: string): Pick<StatBar, 'fillClass' | 'fillColor' | 'fillEdge'> {
  if (stat === 'color' && key !== 'land') {
    return {
      fillClass: '',
      fillColor: bucketColor('color', key),
      fillEdge: bucketEdge('color', key),
    }
  }
  const none = { fillColor: null, fillEdge: null }
  if (stat === 'color') return { fillClass: 'bg-muted-foreground', ...none }
  if (stat === 'rarity') return { fillClass: RARITY_FILL[key] ?? 'bg-primary', ...none }
  return { fillClass: 'bg-primary', ...none }
}

/** A bucket's share of `denominator` (0 when there is nothing to divide by). */
export function shareOf(count: number, denominator: number): number {
  return denominator > 0 ? count / denominator : 0
}

/** Dress a stat's buckets as bars, in the server's (display) order. */
export function statBars(stat: BarStat, buckets: SetStatBucket[], denominator: number): StatBar[] {
  return buckets.map((bucket) => ({
    key: bucket.key,
    label: statLabel(stat, bucket.key),
    count: bucket.count,
    share: shareOf(bucket.count, denominator),
    ...fill(stat, bucket.key),
  }))
}

/** A 0–1 share as a whole percent (`0.4567` → `46%`); a non-zero share under half a percent
 * reads `<1%` rather than a false `0%`, and a share short of the whole reads `>99%` rather
 * than a false `100%`. */
export function formatShare(share: number): string {
  if (share > 0 && share < 0.005) return '<1%'
  if (share < 1 && share >= 0.995) return '>99%'
  return `${Math.round(share * 100)}%`
}

/** "1 card" / "3 printings" — one count wording. */
export function countOf(count: number, noun: 'card' | 'printing'): string {
  return `${count.toLocaleString()} ${count === 1 ? noun : `${noun}s`}`
}

/** The new-vs-reprint split as three segments over the set's cards, unknown last; a segment
 * with nothing in it is left out. */
export function reprintSegments(
  reprints: SetReprints,
): { key: 'new' | 'reprint' | 'unknown'; label: string; count: number; share: number }[] {
  const total = reprints.new_cards + reprints.reprints + reprints.unknown
  return [
    { key: 'new' as const, label: 'New', count: reprints.new_cards },
    { key: 'reprint' as const, label: 'Reprints', count: reprints.reprints },
    { key: 'unknown' as const, label: 'Unknown', count: reprints.unknown },
  ]
    .filter((segment) => segment.count > 0)
    .map((segment) => ({ ...segment, share: shareOf(segment.count, total) }))
}

/** Which sections a set has anything to say in — each hides rather than draw a blank. */
export interface StatSections {
  colors: boolean
  rarities: boolean
  curve: boolean
  types: boolean
  keywords: boolean
  artists: boolean
  reprints: boolean
  cost: boolean
  concentration: boolean
}

export function statSections(stats: SetStats): StatSections {
  return {
    colors: stats.colors.length > 0,
    rarities: stats.rarities.length > 0,
    curve: stats.curve_cards > 0 && stats.mana_curve.length > 0,
    types: stats.card_types.length > 0,
    keywords: stats.keywords.length > 0,
    artists: stats.artists.length > 0,
    reprints: stats.reprints != null,
    cost: stats.cost != null,
    concentration: stats.cost?.top_share != null,
  }
}

/** Whether the set has any printings to describe at all. */
export function hasStats(stats: SetStats | undefined): boolean {
  return (stats?.printings ?? 0) > 0
}

/** The search (the set page's own `?q=`) for the cards carrying a keyword. */
export function keywordQuery(keyword: string): string {
  return `kw:"${keyword.replace(/"/g, '')}"`
}

/** The search for an artist's printings — `a="<name>"`, one whole credited artist (the card
 * page's and the artist leaderboard's link too), so "Ann Lee" never lists "Joann Lee". The
 * set's own split keeps a joint credit whole unless it has one id per name; either way the
 * name is a whole run of the credit, so the link finds every printing the row counts. */
export function artistQuery(artist: string): string {
  return setExactArtist('', artist)
}

/** The priced share of a set's printings, for the cost block's coverage line. */
export function pricedShare(cost: SetCost): number {
  return shareOf(cost.priced, cost.priced + cost.unpriced)
}
