import type { TagBrowseParams, TagKind } from '@/lib/api'
import { statsPagePath } from '@/lib/statsPages'
import { TAG_KIND_COPY } from '@/lib/tagKinds'

// The tag browser's pure half: its two URLs, the sort vocabulary the URL keeps, how a sort
// maps onto the endpoint's `sort`/`dir`, and the wording of what a tag's count counts. The
// browser's URL names the kinds the way the UI does ("function" / "art"); the API's client
// keys them `oracle` / `art` (the Tagger vocabularies' own names).

/** The browser's kind as its URL spells it. */
export type TagBrowseKind = 'function' | 'art'

export const TAG_BROWSE_KINDS: readonly TagBrowseKind[] = ['function', 'art']

/** The API client's kind for a URL kind. */
export function tagKindFor(kind: TagBrowseKind): TagKind {
  return kind === 'function' ? 'oracle' : 'art'
}

/** Where a kind's browser lives: `/stats/{game}/tags/{function,art}`. */
export function tagBrowsePagePath(game: string, kind: TagBrowseKind): string {
  return statsPagePath(game, `tags/${kind}`)
}

/** The browser's lead-in per kind; its heading, nouns and count unit are the shared
 * `TAG_KIND_COPY` (the tag filter's and card panel's own words). */
export const TAG_BROWSE_BLURB: Record<TagBrowseKind, string> = {
  function:
    'What cards do — ramp, removal, card draw and more — from the community-maintained ' +
    'Scryfall Tagger. Each count is the distinct cards carrying the tag.',
  art:
    'What card artwork depicts, from the community-maintained Scryfall Tagger. Each count is ' +
    'the distinct artworks carrying the tag, so a reprinted painting counts once.',
}

/** The kind's name ("Function tags" / "Art tags") — the switch's label. */
export function tagBrowseLabel(kind: TagBrowseKind): string {
  return TAG_KIND_COPY[tagKindFor(kind)].label
}

/** The browser's heading ("Browse function tags") — distinct from the function-tags stats
 * page's own "Function tags". */
export function tagBrowseTitle(kind: TagBrowseKind): string {
  return `Browse ${tagBrowseLabel(kind).toLowerCase()}`
}

/** "1 card" / "1,234 artworks" — a tag's count in its own unit. */
export function countLabel(kind: TagBrowseKind, count: number): string {
  const unit = TAG_KIND_COPY[tagKindFor(kind)].countUnit
  return `${count.toLocaleString('en-US')} ${count === 1 ? unit.replace(/s$/, '') : unit}`
}

/** "1,234 function tags" — the total line. */
export function totalLabel(kind: TagBrowseKind, total: number): string {
  const noun = TAG_KIND_COPY[tagKindFor(kind)].noun
  return `${total.toLocaleString('en-US')} ${total === 1 ? noun : `${noun}s`}`
}

/** The orders the browser offers, as the URL's `?sort=` keeps them (the first the default,
 * left out of the URL). */
export const TAG_BROWSE_SORTS = [
  { value: 'count-desc', label: 'Most used' },
  { value: 'count-asc', label: 'Least used' },
  { value: 'name-asc', label: 'A–Z' },
  { value: 'name-desc', label: 'Z–A' },
] as const

export type TagBrowseSortKey = (typeof TAG_BROWSE_SORTS)[number]['value']

export const DEFAULT_TAG_BROWSE_SORT: TagBrowseSortKey = 'count-desc'

export const TAG_BROWSE_SORT_KEYS: readonly string[] = TAG_BROWSE_SORTS.map((s) => s.value)

/** How many tags one page shows (the endpoint's default). */
export const TAG_BROWSE_PAGE_SIZE = 60

/** The endpoint's parameters for a page of the browser — always a known `sort` and `dir` (an
 * unknown one is a 422), an unknown URL sort falling back to the default. */
export function tagBrowseParams(sort: string, page: number, q: string): TagBrowseParams {
  const key = (
    TAG_BROWSE_SORT_KEYS.includes(sort) ? sort : DEFAULT_TAG_BROWSE_SORT
  ) as TagBrowseSortKey
  const [by, dir] = key.split('-') as ['count' | 'name', 'asc' | 'desc']
  return {
    sort: by,
    dir,
    page: Math.max(1, Math.floor(page) || 1),
    pageSize: TAG_BROWSE_PAGE_SIZE,
    ...(q.trim() ? { q: q.trim() } : {}),
  }
}
