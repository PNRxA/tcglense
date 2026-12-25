import { request, requestBlob } from './client'
import type { HoldingFinish } from '@/lib/holdingsFilter'
import { makeHoldingApi } from './holdings'
import { makeProductHoldingApi } from './product-holdings'
import type { PriceRange } from './catalog'
import { type PreconListParams, preconQuery } from './precons'
import type {
  BuildablePrecon,
  BuildablePreconDetail,
  BuyList,
  CollectionDropGroup,
  CollectionEntry,
  CollectionMovers,
  CollectionQuantities,
  CollectionRotation,
  CollectionSubtypeGroup,
  CollectionValueChange,
  CollectionValuePoint,
  Page,
} from './generated'

// ---------- Collections (per-user, authenticated) ----------
//
// Every call takes an access `token` (obtained via the auth store's `authFetch`,
// which the `useAuthed*` composables wire up). Card ids are the same external ids
// the public catalog exposes. Paths are built here so they can be unit-tested; the
// heavy lifting (auth header, credentials, JSON) lives in `request`. The wire types
// are generated from the API's Rust DTOs into `./generated` and re-exported here.
//
// The holding core (path builders, list/summary/sets/drops/subtypes fetchers, the
// batched counts fetcher, and the single-entry get/set) is shared with the wish list
// via `makeHoldingApi` — the collection is just the `'collection'` instance whose
// batch-counts leaf is `/owned`. The re-exported names below keep their exact
// signatures. Collection-only surfaces (value history, the daily value change, movers, CSV
// export) stay local.

export type {
  BreakdownBucket,
  CollectionDropGroup,
  CollectionEntry,
  CollectionMover,
  CollectionMoverList,
  CollectionMovers,
  CollectionSealedMover,
  CollectionSealedMoverList,
  CollectionSealedMovers,
  CollectionQuantities,
  CollectionRotation,
  CollectionSet,
  CollectionSubtypeGroup,
  CollectionSummary,
  CollectionValueChange,
  CollectionVisibility,
  HoldingBreakdown,
  TopHolding,
  ValueChange,
} from './generated'

import type { CollectionVisibility } from './generated'

/** Whether the signed-in user's collection for a game is public, plus their handle. */
export function getCollectionVisibility(
  token: string,
  game: string,
): Promise<CollectionVisibility> {
  return request<CollectionVisibility>(`/api/collection/${encodeURIComponent(game)}/visibility`, {
    token,
  })
}

/** A partial update to a game's collection visibility + landing display prefs (issues
 * #361/#362, #381). Any omitted field is left unchanged server-side, so the sharing toggle
 * and each display toggle PATCH only their own field. */
export interface CollectionVisibilityPatch {
  public?: boolean
  show_value_chart?: boolean
  show_movers?: boolean
}

/** Patch a game's collection visibility / landing display prefs. Enabling public requires
 * a username first — the server 409s otherwise, which the SPA branches on to prompt the
 * username step. */
export function setCollectionVisibility(
  token: string,
  game: string,
  patch: CollectionVisibilityPatch,
): Promise<CollectionVisibility> {
  return request<CollectionVisibility>(`/api/collection/${encodeURIComponent(game)}/visibility`, {
    method: 'PUT',
    body: patch,
    token,
  })
}

/** Owned counts for a batch of cards, keyed by external card id (owned cards only) —
 * the `data` payload of the wire `DataBody<HashMap<..>>` response. */
export type OwnedCountsMap = Record<string, CollectionQuantities>

/** A page of collection entries plus pagination cursors. */
export type CollectionPage = Page<CollectionEntry>

export interface CollectionListParams {
  page?: number
  pageSize?: number
  /** Scryfall-style search query (same syntax as the catalog card lists). */
  q?: string
  /** Sort key (`updated`/`name`/`rarity`/`released`/`cmc`/`price`). */
  sort?: string
  dir?: 'asc' | 'desc'
  /** Set-code scope: only cards from this set, ANDed with `q`. Absent = every set. */
  set?: string
  /** With a `set` scope, span the set's whole group (root + related sub-sets) instead
   * of just the one set — the collection mirror of the catalog's `include_related`. */
  includeRelated?: boolean
  /** Copy-count filter (issue #677): keep rows holding at least this many copies. Its own
   * query param, never folded into `q` — the Scryfall grammar knows nothing about it. */
  minCopies?: number
  /** Copy-count filter: keep rows holding at most this many copies (the server 422s a
   * `max_copies` below `min_copies`). */
  maxCopies?: number
  /** Which counter the copy bounds read: `any` (regular + foil, the default), `regular` or
   * `foil` — each of the latter also requiring at least one copy of that finish, so a bare
   * `finish=foil` means "cards I hold any foil of". */
  finish?: HoldingFinish
  /** Keep the cards about to leave Standard (the server decides which). Its own query param,
   * never folded into `q`. */
  leavingStandard?: boolean
}

/** A page of collection drop groups — `total`/pagination count *drops*, not cards. */
export type CollectionDropGroupPage = Page<CollectionDropGroup>

/** Params for the by-drop owned-cards view (paginated by drop). */
export interface CollectionDropsParams {
  page?: number
  pageSize?: number
  /** Scryfall-style search query (same syntax as the catalog card lists). */
  q?: string
  /** Copy-count filter (issue #677) — the same three params the flat listing takes, applied
   * to the held cards within each group. */
  minCopies?: number
  maxCopies?: number
  finish?: HoldingFinish
  /** The same "leaving Standard" filter, applied to the held cards within each group. */
  leavingStandard?: boolean
}

/** A page of collection sub-type groups — `total`/pagination count *sub-types*, not cards. */
export type CollectionSubtypeGroupPage = Page<CollectionSubtypeGroup>

// The shared holding core for a collection: base `/api/collection`, batch-counts leaf
// `/owned`. Each member is re-exported below under its existing name/signature.
const api = makeHoldingApi('collection', 'owned')

/** Relative `/api/collection/...` path for a user's collection in a game. */
export const collectionPath = api.path

/** Relative `/api/collection/{game}/cards/{id}` path for one card's holding. */
export const collectionEntryPath = api.entryPath

/** The signed-in user's owned cards for a game, most-recently-updated first. */
export const getCollection = api.list

/** Aggregate stats (unique cards, total copies, estimated value) for the collection,
 * optionally scoped to a single set (the per-set collection view). `bulkMaxCents` (in
 * cents) sets the cutoff the server splits the bulk subtotal at; omitted = the server
 * default ($1). */
export const getCollectionSummary = api.summary

/** The sets the user owns cards in, newest set first — the per-set collection landing.
 * `bulkMaxCents` sets each tile's bulk cutoff, matching the summary header. */
export const getCollectionSets = api.sets

/** Relative `/api/collection/{game}/breakdown` path (issue #680). */
export const collectionBreakdownPath = api.breakdownPath

/** Where the collection's value sits — by rarity, colour identity, card type and finish,
 * plus the top holdings by held value. Carries the bulk-threshold preference so the
 * embedded summary's bulk slice matches the landing header. */
export const getCollectionBreakdown = api.breakdown

/** Relative `/api/collection/{game}/rotation` path. */
export function collectionRotationPath(game: string): string {
  return `/api/collection/${encodeURIComponent(game)}/rotation`
}

/** What the user owns that is about to leave Standard, or `null` when no rotation is coming up
 * or nothing owned leaves. Collection only: a wish list has no copies to lose. */
export function getCollectionRotation(
  token: string,
  game: string,
): Promise<{ data: CollectionRotation | null }> {
  return request<{ data: CollectionRotation | null }>(collectionRotationPath(game), { token })
}

/** Relative `/api/collection/{game}/sets/{code}/drops` path (paginated by drop). */
export const collectionSetDropsPath = api.setDropsPath

/** The signed-in user's owned cards in a drop-grouped set (e.g. Secret Lair), grouped by
 * Secret Lair drop and paginated by drop. Only valid for sets where `has_drops` is true. */
export const getCollectionSetDrops = api.getSetDrops

/** Relative `/api/collection/{game}/sets/{code}/subtypes` path (paginated by sub-type). */
export const collectionSetSubtypesPath = api.setSubtypesPath

/** The signed-in user's owned cards in a set, grouped by card sub-type (treatment) and
 * paginated by sub-type. Offered where the tile's `has_subtypes` is true. */
export const getCollectionSetSubtypes = api.getSetSubtypes

/** Owned counts for the given card ids that the user owns, keyed by external id (cards
 * they don't own are simply absent) — POSTed to `.../owned` and batched under the id cap. */
export const getCollectionOwned = api.counts

/** Relative `/api/collection/{game}/cards/export` path for the owned-card search's
 * `.txt` export — the collection browse's mirror of the catalog's card-search export. */
export const collectionCardExportPath = api.cardExportPath

/** Download the owned-card search's whole result set as a `.txt` file: real owned
 * counts, one line per non-empty finish (foil copies tagged ` *F*`), honouring the same
 * `q`/`set`/`includeRelated`/`sort`/`dir` the browse grid queried with. */
export const exportCollectionCards = api.exportCardsFile

/** How many copies of one card the user owns (zeros when not in the collection). */
export const getCollectionEntry = api.getEntry

/** Set the owned counts for one card (absolute, not a delta). Both zero removes it. */
export const setCollectionEntry = api.setEntry

/** Relative `/api/collection/{game}/cards/{id}/adjust` path for the additive write. */
export const collectionAdjustPath = api.adjustPath

/** Change the owned counts for one card by a signed delta (atomic server-side; a removal
 * saturates at zero, both zero removes it). Resolves to the resulting counts. */
export const adjustCollectionEntry = api.adjustEntry

// Sealed products use the same holding contract as the wish list's products, backed by
// the independent collection_product_items table (#435).
const productApi = makeProductHoldingApi('collection', 'owned')

export type { ProductHoldingEntry, ProductHoldingSet, ProductHoldingSummary } from './generated'
export type { ProductHoldingPage as CollectionProductPage } from './product-holdings'

export const collectionProductsPath = productApi.productsPath
export const collectionProductEntryPath = productApi.entryPath
export const collectionProductSummaryPath = productApi.summaryPath
export const collectionProductCountsPath = productApi.countsPath
export const getCollectionProducts = productApi.list
/** Every set the user owns sealed products in, newest set first — the set tiles the
 * collection landing clicks through into a set-scoped products list. */
export const getCollectionProductSets = productApi.listSets
export const getCollectionProductEntry = productApi.getEntry
export const setCollectionProductEntry = productApi.setEntry
export const getCollectionProductSummary = productApi.summary
export const getCollectionProductCounts = productApi.counts

/** A single day of the collection's two value series, shaped like the shared price chart:
 * `usd` carries cards and `usd_foil` carries sealed products. The field names are chart
 * plumbing only; GameCollectionView supplies the semantic series labels. */
export interface CollectionValueSeriesPoint {
  date: string
  usd: string | null
  usd_foil: string | null
}

/** Relative `/api/collection/{game}/value-history` path, with an optional `range`. */
export function collectionValueHistoryPath(game: string, range?: PriceRange): string {
  const qs = range ? `?range=${encodeURIComponent(range)}` : ''
  return `/api/collection/${encodeURIComponent(game)}/value-history${qs}`
}

/**
 * The signed-in user's card and sealed-product values over time for a game, across the same
 * `?range` windows as the per-item price charts. The two wire values map onto the shared
 * chart's primary/secondary fields.
 */
export async function getCollectionValueHistory(
  token: string,
  game: string,
  range?: PriceRange,
): Promise<{ data: CollectionValueSeriesPoint[] }> {
  const response = await request<{ data: CollectionValuePoint[] }>(
    collectionValueHistoryPath(game, range),
    { token },
  )
  return {
    data: response.data.map((point) => ({
      date: point.date,
      usd: point.value_usd,
      usd_foil: point.sealed_value_usd,
    })),
  }
}

/** One price-movement window key — the `?window=` token the movers and value-change endpoints
 * share (and the movers' response field names). */
export type MoverWindow = 'day' | 'week' | 'month' | 'year' | 'two_year' | 'three_year' | 'all_time'

/** The baseline floors (whole USD) the percentage mover lists accept — the `?min_price=` tokens
 * the collection movers and the market trends share; anything else is a 422. */
export type MoverMinPrice = 1 | 5 | 20 | 100

/** Relative `/api/collection/{game}/value-change` path, optionally scoped to one window
 * (absent = the server's week default). */
export function collectionValueChangePath(game: string, window?: MoverWindow): string {
  const base = `/api/collection/${encodeURIComponent(game)}/value-change`
  return window ? `${base}?window=${window}` : base
}

/**
 * How much the signed-in user's collection moved over a window: the card, sealed-product and
 * rolled-up values at the latest captured day plus the signed difference from the window's
 * baseline — the delta the landing shows beside each total. `window` takes the movers'
 * tokens and defaults to a week server-side. Every figure is null when nothing owned has
 * captured price history. Per-user + authenticated.
 */
export function getCollectionValueChange(
  token: string,
  game: string,
  window?: MoverWindow,
): Promise<CollectionValueChange> {
  return request<CollectionValueChange>(collectionValueChangePath(game, window), { token })
}

/** Relative `/api/collection/{game}/movers` path, optionally scoped to one window and to a
 * percentage-list floor (absent = the server's $1 default). */
export function collectionMoversPath(
  game: string,
  window?: MoverWindow,
  minPrice?: MoverMinPrice,
): string {
  const base = `/api/collection/${encodeURIComponent(game)}/movers`
  const search = new URLSearchParams()
  if (window) search.set('window', window)
  if (minPrice != null) search.set('min_price', String(minPrice))
  const query = search.toString()
  return query ? `${base}?${query}` : base
}

/**
 * The signed-in user's biggest gain/loss movements across the cards and sealed products they
 * own, ranked by `$` change and — above the `minPrice` baseline floor — by `%` change. With no
 * `window` the response carries every window (1d / 7d / 30d / 1y / 2y / 3y /
 * all-time); passing one fetches only that date range on demand — the other windows come back
 * empty — so a landing that only shows its default window doesn't pay to compute the rest. Both
 * the card lists and the parallel sealed series are returned for the requested window.
 * Per-user + authenticated.
 */
export async function getCollectionMovers(
  token: string,
  game: string,
  window?: MoverWindow,
  minPrice?: MoverMinPrice,
): Promise<CollectionMovers> {
  return request<CollectionMovers>(collectionMoversPath(game, window, minPrice), { token })
}

/** Which provider-shaped CSV a collection export produces. */
export type CollectionExportFormat = 'archidekt' | 'moxfield'

/** Relative `/api/collection/{game}/export` path for a CSV export in the given shape. */
export function collectionExportPath(game: string, format: CollectionExportFormat): string {
  return `/api/collection/${encodeURIComponent(game)}/export?format=${format}`
}

/**
 * Download the signed-in user's whole collection as a provider-shaped CSV (Archidekt or
 * Moxfield). A file response, so it goes through the shared blob fetcher rather than the
 * JSON `request` wrapper.
 */
export function exportCollectionCsv(
  token: string,
  game: string,
  format: CollectionExportFormat,
): Promise<Blob> {
  return requestBlob(collectionExportPath(game, format), token)
}

// ---------- What can I build (issue #762) ----------
//
// The game's precons measured against the caller's whole collection: a separate, authed,
// no-store read — never a field on the public precon payload, which stays anonymous and
// CDN-cached. Every count is copies of the deck proper (command zone + mainboard, never the
// sideboard), owned by card (any printing, regular and foil together); `share` leaves basic
// lands out. The ranking takes the public browse's own filters through its own encoder
// (`preconQuery`), so the two can't hold different decks for the same filter. All three
// reads are in the per-user Analytics rate class.

export type { BuildablePrecon, BuildablePreconDetail } from './generated'

/** How the ranking orders: `share` (closest to complete, the default) or `cost` (cheapest to
 * finish — complete decks first, then known costs cheapest first, then floors). */
export type BuildableSort = 'share' | 'cost'

/** The browse's filters and paging, with the ranking's own sort in place of the browse's. */
export interface BuildablePreconsParams extends Omit<PreconListParams, 'sort' | 'group'> {
  sort?: BuildableSort
}

const buildableBase = (game: string): string =>
  `/api/collection/${encodeURIComponent(game)}/buildable/precons`

/** Relative path of a page of the ranking. */
export function buildablePreconsPath(game: string, params: BuildablePreconsParams = {}): string {
  return `${buildableBase(game)}${preconQuery(params)}`
}

/** Relative path of one precon's missing cards (`/buy-list` appended for its buy list). */
export function buildablePreconPath(game: string, slug: string): string {
  return `${buildableBase(game)}/${encodeURIComponent(slug)}`
}

/** A page of the game's precons ranked against the caller's collection. */
export function listBuildablePrecons(
  token: string,
  game: string,
  params?: BuildablePreconsParams,
): Promise<Page<BuildablePrecon>> {
  return request<Page<BuildablePrecon>>(buildablePreconsPath(game, params), { token })
}

/** One precon's ranking row and its missing cards as the needed list's rows. 404 for an
 * unknown slug. */
export function getBuildablePrecon(
  token: string,
  game: string,
  slug: string,
): Promise<BuildablePreconDetail> {
  return request<BuildablePreconDetail>(buildablePreconPath(game, slug), { token })
}

/** One precon's missing cards as the shared bulk-buy list (500-row cap) — the same shape the
 * needed list's buy list returns, so the buy dialog takes it as a source unchanged. */
export function getBuildablePreconBuyList(
  token: string,
  game: string,
  slug: string,
): Promise<BuyList> {
  return request<BuyList>(`${buildablePreconPath(game, slug)}/buy-list`, { token })
}
