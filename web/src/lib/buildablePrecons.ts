import type { BuildablePrecon, BuildableSort, NeededCard } from '@/lib/api'

// The wording of "what can I build" (issue #762): how much of a precon the reader's collection
// already holds, and what finishing it costs — stated once, so the browse tile and the precon
// page's "to finish" panel say the same thing about the same row.
//
// The counting rules are the server's, and every line here has to stay true to them: copies of
// the deck proper (command zone + mainboard, never the sideboard), owned by card — any printing,
// regular and foil together — and the percentage leaves basic lands out. Money is each missing
// copy at its cheapest printing; an unpriced card is counted, never valued at $0, so a cost with
// an unpriced card behind it is a floor and one with nothing priced is not a cost at all.

/** The two ranking sorts, in the order the browse's sort menu offers them. They exist only for
 * a signed-in reader: the public browse's own sorts are untouched. */
export const BUILDABLE_SORTS: readonly { value: BuildableSort; label: string }[] = [
  { value: 'share', label: 'Closest to complete' },
  { value: 'cost', label: 'Cheapest to finish' },
]

export function isBuildableSort(value: unknown): value is BuildableSort {
  return value === 'share' || value === 'cost'
}

/** The one-paragraph statement of what the ranking counts, for the page that shows it. */
export const BUILDABLE_RULES_NOTE =
  'Ranked against your collection: any printing counts, foil and regular together. ' +
  'Basic lands aren’t part of the percentage, and only the deck itself counts — not its sideboard.'

/** Nothing left to get — every copy of the deck proper is held, basic lands included. */
export function isComplete(row: Pick<BuildablePrecon, 'missing_count'>): boolean {
  return row.missing_count === 0
}

/** `share` (0–1) as a whole percentage (0–100), **floored** so a deck one card short never
 * reads 100. Floored on the server's own basis — `share` arrives rounded to four decimals — so
 * an exact share keeps its point: `0.58 * 100` is `57.99…` in floating point, `5800 / 100` is
 * 58. The label ({@link formatShare}) and the tile's meter both read it, so they agree. */
export function sharePercent(share: number): number {
  const clamped = Math.min(1, Math.max(0, share))
  return Math.floor(Math.round(clamped * 10000) / 100)
}

/** `share` (0–1) as a whole percentage, **floored** so a deck one card short never reads
 * "100%", and a deck with a sliver held never reads "0%". */
export function formatShare(share: number): string {
  if (share >= 1) return '100%'
  if (share <= 0) return '0%'
  const pct = sharePercent(share)
  return pct === 0 ? '<1%' : `${pct}%`
}

/** "83% · 12 cards to go", "83% · 12 cards + 5 basic lands to go", "100% · just 5 basic lands
 *  to go", or "Complete" — the percentage leaves basic lands out, so the count beside it does
 *  too and names the basics on their own rather than letting them read as a shortfall the
 *  percentage hid. Counts are physical cards (copies). */
export function buildableProgressLine(
  row: Pick<BuildablePrecon, 'share' | 'missing_count' | 'nonbasic_missing_count'>,
): string {
  if (isComplete(row)) return 'Complete'
  const basics = row.missing_count - row.nonbasic_missing_count
  const pct = formatShare(row.share)
  if (row.nonbasic_missing_count === 0) return `${pct} · just ${basicLands(basics)} to go`
  const cards = plural(row.nonbasic_missing_count, 'card')
  return basics > 0 ? `${pct} · ${cards} + ${basicLands(basics)} to go` : `${pct} · ${cards} to go`
}

/** The cost to finish as the tile and the precon page state it: "$41.20 to finish", or "at
 *  least $41.20 to finish" when an unpriced missing card makes the sum a floor. A shortfall
 *  with no price anywhere says so — "no prices for the missing cards", never "$0" and never a
 *  blank that reads as a value that failed to load. `null` only for a complete deck. */
export function buildableCostLine(
  row: Pick<BuildablePrecon, 'missing_count' | 'missing_cheapest_usd' | 'missing_unpriced_cards'>,
  formatUsd: (raw: string | null | undefined) => string | null,
): { text: string; title: string } | null {
  if (isComplete(row)) return null
  const cost = formatUsd(row.missing_cheapest_usd)
  if (!cost) {
    return {
      text: 'no prices for the missing cards',
      title: 'None of the missing cards has a price yet, so there is no cost to finish to show.',
    }
  }
  const unpriced = row.missing_unpriced_cards
  const floor = unpriced > 0
  return {
    text: floor ? `at least ${cost} to finish` : `${cost} to finish`,
    title: floor
      ? `The missing cards at their cheapest printings; ${plural(unpriced, 'card')} ` +
        `${unpriced === 1 ? 'has' : 'have'} no price, so it costs at least this.`
      : 'The missing cards at their cheapest printings.',
  }
}

/** The "the deck runs 2 · own 1" line under one of a precon's missing cards. "own" is the
 *  collection's copies of the card in any printing, both finishes. */
export function preconWantLine(entry: Pick<NeededCard, 'required' | 'owned'>): string {
  return `deck runs ${entry.required} · own ${entry.owned}`
}

/** The "need N" badge's explanation on a precon's missing card. */
export function preconNeedTitle(entry: Pick<NeededCard, 'needed' | 'required' | 'owned'>): string {
  return (
    `You need ${entry.needed} more: the deck runs ${entry.required} and your collection ` +
    `holds ${entry.owned} in any printing`
  )
}

/** The per-card price line's explanation on a precon's missing card. */
export function preconPriceTitle(entry: Pick<NeededCard, 'needed'>): string {
  return (
    `The ${entry.needed} missing ${entry.needed === 1 ? 'copy' : 'copies'} at the printing ` +
    'the deck ships, then at the cheapest printing'
  )
}

function basicLands(n: number): string {
  return `${n} basic ${n === 1 ? 'land' : 'lands'}`
}

function plural(n: number, noun: string): string {
  return `${n} ${n === 1 ? noun : `${noun}s`}`
}
