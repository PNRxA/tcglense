import { request } from './client'
import type {
  CardPreconRef,
  CollectionAddSummary,
  DeckDetail,
  Page,
  PreconDeck,
  PreconDeckDetail,
  PreconFacets,
  PreconCatalogStats,
  PreconGroup,
} from './generated'

// ---------- Preconstructed decks (public catalog + one authed write) ----------
//
// The decklists a publisher shipped: Commander decks, Planeswalker / Challenger / Starter
// decks, Jumpstart themes, intro packs — derived from MTGJSON during the sealed sync. A Secret
// Lair drop is a product's contents, not a deck, so it is excluded at derivation.
// They're *catalog* data, not the user's, so the list/facets/detail reads take no token and
// live beside `products` rather than `decks`. The two writes are authed: copying a precon into
// your own decks returns a normal `DeckDetail`, so the caller navigates to the deck page it
// just created exactly as the public-deck copy does, and adding its cards to your collection
// returns what landed, like the deck's own add.
//
// A precon is addressed by its **slug** (`turtle-power-tmc`), never an id: the tables are
// rebuilt wholesale on every sync, so ids are re-minted while a slug is stable.

export type { CardPreconRef, PreconCardEntry, PreconDeck, PreconDeckDetail } from './generated'
export type { PreconFaceCard, PreconFacets, PreconGroup, PreconSetRef } from './generated'
export type { PreconTypeRef } from './generated'
export type { PreconCatalogStats, PreconColorIdentityCount, PreconStaple } from './generated'
export type { PreconStatsDeckRef, PreconValuableCard, PreconValueRow } from './generated'
export type { PreconValueStats, PreconYearStats } from './generated'

/** A page of precon decks plus pagination cursors. */
export type PreconPage = Page<PreconDeck>

/** A page of **groups**, each with its precon decks — the grouped views' payload. Paginated by
 *  group, so a group's decks are never split across a page boundary. */
export type PreconGroupPage = Page<PreconGroup>

/** What a grouped listing buckets by: the set that published the decks, or the deck type. */
export type PreconGrouping = 'set' | 'type'

/** Reactive list controls for the precon browse view. Like the sealed list, `q` is a plain
 * name substring (not Scryfall syntax) and `set`/`type` are equality filters. */
export interface PreconListParams {
  page?: number
  pageSize?: number
  q?: string
  /** Restrict to one set (its `set_code`). */
  set?: string
  /** With `set`, span its whole catalog group (root + related sub-sets) instead of the one
   *  code — the precon mirror of the card listing's own related view. */
  includeRelated?: boolean
  /** Restrict to one deck type, e.g. `Commander Deck` (see the facets endpoint). */
  type?: string
  /** `released` (default, newest first), `name`, or `price` (most valuable first). */
  sort?: string
  /** Grouped listings only: `set` (default) or `type`. */
  group?: PreconGrouping
}

/** Encode the precon-list query params, skipping falsy values, in a fixed order. Exported for
 * the collection's "what can I build" ranking (issue #762), which takes the browse's own
 * filters — one encoder, so the two reads can't drift apart on what a filter means. */
export function preconQuery(params: PreconListParams = {}): string {
  const search = new URLSearchParams()
  if (params.page) search.set('page', String(params.page))
  if (params.pageSize) search.set('page_size', String(params.pageSize))
  if (params.q) search.set('q', params.q)
  if (params.set) search.set('set', params.set)
  // Only meaningful alongside a set, and the server ignores it otherwise — but keep it off the
  // URL entirely there, so an unscoped listing has one canonical (cacheable) query string.
  if (params.set && params.includeRelated) search.set('include_related', 'true')
  if (params.type) search.set('type', params.type)
  if (params.sort) search.set('sort', params.sort)
  if (params.group) search.set('group', params.group)
  const qs = search.toString()
  return qs ? `?${qs}` : ''
}

const base = (game: string): string => `/api/games/${encodeURIComponent(game)}/precons`

/** A page of a game's preconstructed decks (name search + set/type filters + sort). */
export function listPrecons(
  game: string,
  params?: PreconListParams,
  signal?: AbortSignal,
): Promise<PreconPage> {
  return request<PreconPage>(`${base(game)}${preconQuery(params)}`, { signal })
}

/** The same decks bucketed — by set (default) or by deck type — and paginated by group. */
export function listPreconGroups(
  game: string,
  params?: PreconListParams,
  signal?: AbortSignal,
): Promise<PreconGroupPage> {
  return request<PreconGroupPage>(`${base(game)}/groups${preconQuery(params)}`, { signal })
}

/** The deck types + sets that actually have precons, with counts — the filter vocabulary. */
export function getPreconFacets(
  game: string,
  signal?: AbortSignal,
): Promise<{
  data: PreconFacets
}> {
  return request<{ data: PreconFacets }>(`${base(game)}/facets`, { signal })
}

/** The precons containing a card — **any printing** of it, on any board — newest deck
 * first, the card page's "appears in" read. One page (the browse's default size, 60) is
 * plenty for the panel; `total` still reports the full count for the heading. */
export function getCardPrecons(
  game: string,
  id: string,
  signal?: AbortSignal,
): Promise<Page<CardPreconRef>> {
  const g = encodeURIComponent(game)
  const i = encodeURIComponent(id)
  return request<Page<CardPreconRef>>(`/api/games/${g}/cards/${i}/precons`, { signal })
}

/** One precon in full: header, value summary, every card in board order, sealed product. */
export function getPrecon(game: string, slug: string): Promise<PreconDeckDetail> {
  return request<PreconDeckDetail>(`${base(game)}/${encodeURIComponent(slug)}`)
}

/** Copy a precon into the caller's own decks, returning the new deck's full detail. */
export function copyPrecon(token: string, game: string, slug: string): Promise<DeckDetail> {
  const g = encodeURIComponent(game)
  const s = encodeURIComponent(slug)
  return request<DeckDetail>(`/api/decks/${g}/precons/${s}/copy`, { method: 'POST', token })
}

/** Add every card the precon ships (command zone, deck and sideboard) to the caller's
 * collection, **on top of** what they already own — "I bought this precon". Additive by
 * design, like the deck's own `addDeckToCollection`; returns what was added. */
export function addPreconToCollection(
  token: string,
  game: string,
  slug: string,
): Promise<CollectionAddSummary> {
  const g = encodeURIComponent(game)
  const s = encodeURIComponent(slug)
  return request<CollectionAddSummary>(`/api/decks/${g}/precons/${s}/collection`, {
    method: 'POST',
    token,
  })
}

/** The catalog-wide precon stats (`GET /api/games/{game}/stats/precons`): staples, decks per
 * year and type, colour-identity spread, estimated value vs MSRP and the priciest printings
 * shipped. No parameters — one body per game, the same for every visitor (CDN + ETag cached);
 * an unknown game is a 404. */
export function getPreconCatalogStats(
  game: string,
  signal?: AbortSignal,
): Promise<PreconCatalogStats> {
  return request<PreconCatalogStats>(`/api/games/${encodeURIComponent(game)}/stats/precons`, {
    signal,
  })
}
