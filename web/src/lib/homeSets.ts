import type { CardSet } from '@/lib/api'
import { parseReleaseDate } from '@/lib/releaseDate'

/**
 * The catalog's set list boiled down to Home's "newest sets": already out, newest first. Sets
 * that belong to another (its tokens, promos, Commander decks) are left out — a release brings
 * several, and they would crowd every other set off the list — as are sets with no cards yet.
 */
export function newestSets(sets: readonly CardSet[], today: Date, limit: number): CardSet[] {
  return sets
    .filter((set) => {
      const released = set.released_at ? parseReleaseDate(set.released_at) : null
      return released != null && released <= today && !set.parent_set_code && set.card_count > 0
    })
    .sort((a, b) => (b.released_at ?? '').localeCompare(a.released_at ?? ''))
    .slice(0, limit)
}
