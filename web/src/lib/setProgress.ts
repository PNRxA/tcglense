import type { CollectionSet } from '@/lib/api'
import { byCardsOwned, setValue } from '@/lib/holdingOverview'
import { plural } from '@/lib/plural'
import { setMatchesQuery } from '@/lib/setGroups'

// The pure half of the collection's set-progress page (views/CollectionSetProgressView.vue): how
// far along each held set is, and the ways to order and narrow the list.

/** Where one collection's set progress lives. */
export function setProgressPath(game: string): string {
  return `/collection/${game}/set-progress`
}

export type SetProgressSort = 'cards' | 'closest' | 'value' | 'newest' | 'name'

export const DEFAULT_SET_PROGRESS_SORT: SetProgressSort = 'cards'

export const SET_PROGRESS_SORTS: readonly { value: SetProgressSort; label: string }[] = [
  { value: 'cards', label: 'Most cards' },
  { value: 'closest', label: 'Closest to complete' },
  { value: 'value', label: 'Most valuable' },
  { value: 'newest', label: 'Newest release' },
  { value: 'name', label: 'Name' },
]

/** The sort a `?sort=` names; anything else is the default. */
export function parseSetProgressSort(raw: unknown): SetProgressSort {
  return SET_PROGRESS_SORTS.find((sort) => sort.value === raw)?.value ?? DEFAULT_SET_PROGRESS_SORT
}

type Counts = Pick<CollectionSet, 'owned_cards' | 'card_count'>

/** Every card of the set is owned. A set whose size isn't known is never complete. */
export function isSetComplete(set: Counts): boolean {
  return set.card_count > 0 && set.owned_cards >= set.card_count
}

/** How much of the set is owned: "60%", floored so a set one card short never reads "100%", and
 * "<1%" for one barely started, which never reads "0%". Null when the set's size isn't known. */
export function setPercentLabel(set: Counts): string | null {
  if (set.card_count <= 0) return null
  if (isSetComplete(set)) return '100%'
  // Multiplied first: whole numbers divide exactly where `0.58 * 100` is 57.99….
  const percent = Math.floor((set.owned_cards * 100) / set.card_count)
  return percent === 0 && set.owned_cards > 0 ? '<1%' : `${percent}%`
}

/** What "closest to complete" ranks by: the share owned, with the finished sets after every set
 * there is still something to find for, and a set of unknown size after those. */
function closeness(set: CollectionSet): number {
  if (set.card_count <= 0) return -2
  return isSetComplete(set) ? -1 : set.owned_cards / set.card_count
}

const byName = (a: CollectionSet, b: CollectionSet) =>
  a.name.localeCompare(b.name, 'en') || a.code.localeCompare(b.code, 'en')

const COMPARE: Record<SetProgressSort, (a: CollectionSet, b: CollectionSet) => number> = {
  cards: byCardsOwned,
  closest: (a, b) => closeness(b) - closeness(a) || byCardsOwned(a, b),
  // A set with nothing priced comes after one worth $0.00.
  value: (a, b) =>
    setValue(b) - setValue(a) ||
    Number(b.owned_value_usd !== null) - Number(a.owned_value_usd !== null) ||
    byCardsOwned(a, b),
  // ISO dates compare as text; an undated set comes last.
  newest: (a, b) => compareText(b.released_at ?? '', a.released_at ?? '') || byName(a, b),
  name: byName,
}

function compareText(a: string, b: string): number {
  return a < b ? -1 : a > b ? 1 : 0
}

/** The held sets whose name or code contains `query`, in `sort` order. A full tie keeps the
 * API's own order (newest first, then code), which is also the landing strip's. */
export function listSetProgress(
  sets: readonly CollectionSet[],
  sort: SetProgressSort,
  query = '',
): CollectionSet[] {
  const wanted = query.trim().toLowerCase()
  return sets.filter((set) => !wanted || setMatchesQuery(set, wanted)).sort(COMPARE[sort])
}

/** "84 sets started, 12 complete"; the second half only once there is one. */
export function setProgressSummary(sets: readonly CollectionSet[]): string {
  const complete = sets.filter(isSetComplete).length
  const started = `${plural(sets.length, 'set')} started`
  return complete ? `${started}, ${complete.toLocaleString('en-US')} complete` : started
}
