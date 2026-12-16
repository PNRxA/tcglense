import type { LocationQuery, LocationQueryRaw } from 'vue-router'
import type { ArtistSort } from '@/lib/api'
import { addTag, setArtist } from '@/lib/searchBuilder'

// The artist-stats page's pure half: where the page lives, its one URL parameter (the
// leaderboard ordering), the card-search links its rows open, and the wording of its figures.
// Nothing here is reactive (`composables/useArtistStats.ts` marries it to the route and the
// query) and nothing re-derives a figure the API already computed.

/** Where a game's artist statistics live. */
export function artistStatsPath(game: string): string {
  return `/stats/${encodeURIComponent(game)}/artists`
}

/**
 * Where a game's full art-tag browse lives. That page is the stats hub's shared tag-browse
 * page and ships with the hub's PR — until it lands this path is the app's not-found page —
 * so it is linked by path, never by route name (an unknown name throws at render).
 */
export function artTagsBrowsePath(game: string): string {
  return `/stats/${encodeURIComponent(game)}/tags/art`
}

export const ARTIST_SORT_OPTIONS: readonly { value: ArtistSort; label: string }[] = [
  { value: 'printings', label: 'Printings' },
  { value: 'illustrations', label: 'Artworks' },
]

export const DEFAULT_ARTIST_SORT: ArtistSort = 'printings'

/** The ordering in the URL (`?sort=illustrations`); anything else is the default. */
export function parseArtistSort(query: LocationQuery): ArtistSort {
  const raw = Array.isArray(query.sort) ? query.sort[0] : query.sort
  return ARTIST_SORT_OPTIONS.some((opt) => opt.value === raw)
    ? (raw as ArtistSort)
    : DEFAULT_ARTIST_SORT
}

/** The route query for an ordering: the default is the bare URL; other keys are kept. */
export function artistSortQuery(sort: ArtistSort, current: LocationQuery): LocationQueryRaw {
  const rest: LocationQueryRaw = { ...current }
  delete rest.sort
  return sort === DEFAULT_ARTIST_SORT ? rest : { ...rest, sort }
}

/**
 * The card-search query for an artist's printings: the `a:` substring filter on their name,
 * not an exact-artist match — so for an artist whose name is part of another credit
 * ("Kev" inside "Kev Walker") the search also lists that credit's printings, more cards than
 * the leaderboard row counts. There is no exact-artist leaf, deliberately; the link's title
 * says "crediting" rather than promising the row's count.
 * written through the shared query builder (so `a:"Rebecca Guay"` is quoted in one place).
 * The search's quoting can't carry a `"`, so a name holding one searches its longest
 * quote-free run instead — still a substring of the stored credit, so it still matches. A
 * co-credited printing (`"A & B"`) matches each of its artists' links: the substring is in
 * the joined credit, which is also how the leaderboard counts it.
 */
export function artistCardsQuery(name: string): string {
  const longest = name
    .split('"')
    .map((part) => part.trim())
    .reduce((best, part) => (part.length > best.length ? part : best), '')
  return setArtist('', longest)
}

/** The card-search query for an art tag: the `art:` filter on its slug. */
export function artTagCardsQuery(slug: string): string {
  return addTag('', 'art', slug)
}

/** The card browse, searching `q`. */
export function cardSearchLink(game: string, q: string) {
  return { path: `/cards/${encodeURIComponent(game)}/cards`, query: { q } }
}

/** An artist's active years: `1994–2010`, a single year, or an em dash when undated. */
export function yearSpan(first: number | null, last: number | null): string {
  if (first == null || last == null) return '—'
  return first === last ? String(first) : `${first}–${last}`
}

/**
 * A 0–1 share as a percent: one decimal under 10%, whole from 10% up (and `<0.1%` for a
 * sliver). Rounded to one decimal **before** the format is picked, so 9.96% reads `10%`,
 * never `10.0%`.
 */
export function formatShare(share: number): string {
  const pct = share * 100
  const tenths = Math.round(pct * 10) / 10
  if (pct > 0 && tenths < 0.1) return '<0.1%'
  return tenths < 10 ? `${tenths.toFixed(1)}%` : `${Math.round(pct)}%`
}

/**
 * A lift as a multiplier: `2.4×` (one decimal), `12×` from ten up — rounded to one decimal
 * first, so 9.96 reads `10×`, never `10.0×`.
 */
export function formatLift(lift: number): string {
  const tenths = Math.round(lift * 10) / 10
  return tenths < 10 ? `${tenths.toFixed(1)}×` : `${Math.round(lift)}×`
}

/** `n` with its noun, singular for one: `1 printing`, `3 printings` (locale-grouped). */
export function countOf(n: number, singular: string, plural = `${singular}s`): string {
  return `${n.toLocaleString()} ${n === 1 ? singular : plural}`
}

/**
 * The leaderboard's count line, true at every size: `shown` rows on screen, `available` with
 * "Show more" (the API's cut), of `total` artists ranked. Empty when no artist is credited
 * (the card says so itself).
 */
export function leaderboardSummary(shown: number, available: number, total: number): string {
  if (total <= 0) return ''
  if (total === 1) return '1 artist credited.'
  if (shown >= total) return `All ${total.toLocaleString()} artists, ranked.`
  const more = available > shown ? ` (${available.toLocaleString()} with “Show more”)` : ''
  return `The top ${shown.toLocaleString()} of ${total.toLocaleString()} artists${more}.`
}

/** The co-credit note under the artist count: singular for one, plain for none. */
export function coCreditNote(multiArtistPrintings: number): string {
  if (multiArtistPrintings <= 0) return 'No printing is co-credited'
  return multiArtistPrintings === 1
    ? '1 co-credited printing counts for each of its artists'
    : `${multiArtistPrintings.toLocaleString()} co-credited printings count for each of their artists`
}
