import type { NeedDemand, NeededCard } from '@/lib/api'

// How the "cards needed" list adds up several decks wanting the same card (issue #762). Two
// different players ask that page two different questions:
//
//   sum — "build every deck at once": four decks running one Sol Ring want four.
//   max — "I move cards between decks": four decks running one Sol Ring want one, the
//         hungriest deck's demand; scoped to one deck, that deck is judged on its own.
//
// It is how the player keeps their cards rather than a question about one visit, so the
// choice persists (stores/deckView) and every needed read follows it — the shopping list, its
// buy list and the deck page's "to finish" line — so the count on a deck and the list it
// links to always agree.

export interface NeedDemandOption {
  value: NeedDemand
  label: string
  hint: string
}

export const NEED_DEMAND_OPTIONS: readonly NeedDemandOption[] = [
  {
    value: 'sum',
    label: 'Every deck at once',
    hint: 'Enough copies for every deck to be built at the same time.',
  },
  {
    value: 'max',
    label: 'I move cards',
    hint: 'You move cards between decks, so a card only counts for the deck that wants the most copies.',
  },
]

/** `sum` is what the list has always answered, so it stays the default. */
export const DEFAULT_NEED_DEMAND: NeedDemand = 'sum'

export function isNeedDemand(value: unknown): value is NeedDemand {
  return value === 'sum' || value === 'max'
}

/** The "want N · own N" line under a shortfall, worded for the scope and the demand mode:
 * unscoped under `max`, `required` is one deck's demand, not every deck's. */
export function neededWantLine(entry: NeededCard, scoped: boolean, demand: NeedDemand): string {
  const want = scoped
    ? `this deck wants ${entry.required}`
    : demand === 'max'
      ? `biggest deck wants ${entry.required}`
      : `want ${entry.required}`
  return `${want} · own ${entry.owned}`
}

/** The "need N" badge's explanation. Game-wide the three numbers add up; scoped under `sum`
 * they need not, since the copies you own may be spoken for by another deck. */
export function neededTitle(entry: NeededCard, scoped: boolean, demand: NeedDemand): string {
  const counts = `(it wants ${entry.required}, you own ${entry.owned})`
  if (!scoped) {
    return demand === 'max'
      ? `You need ${entry.needed} more for the deck that wants the most ${counts}`
      : `You need ${entry.needed} more (your decks want ${entry.required}, you own ${entry.owned})`
  }
  const sharedAway = demand === 'sum' && entry.needed > entry.required - entry.owned
  return sharedAway
    ? `You need ${entry.needed} more for this deck: it wants ${entry.required} and you own ${entry.owned}, but your other decks want those copies too`
    : `You need ${entry.needed} more for this deck ${counts}`
}
