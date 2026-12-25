import { API_URL, listQuery, request, requestBlob } from './client'
import type { HoldingFinish } from '@/lib/holdingsFilter'
import type {
  ArtTagEntry,
  Card,
  CardCombos,
  CardDetail,
  CardSet,
  DropGroup,
  Game,
  IngestStatus,
  KeywordEntry,
  OracleTagEntry,
  Page,
  PricePoint,
  RuleLookup,
  Ruling,
  RulesResponse,
  SearchGroup,
  SubtypeGroup,
} from './generated'

// ---------- Card catalog (public, game-agnostic) ----------
//
// The wire types (`Game`, `CardSet`, `Card`, `Page`, ...) are generated from the
// API's Rust DTOs into `./generated` and re-exported here so importers keep the
// `@/lib/api` entrypoint.

export type {
  ArtTagEntry,
  Card,
  CardCombo,
  CardCombos,
  CardDetail,
  CardFace,
  CardPrices,
  CardSet,
  ComboPiece,
  ComboSummary,
  DropGroup,
  Game,
  IngestStatus,
  KeywordEntry,
  KeywordKind,
  MatchMode,
  OracleTagEntry,
  Page,
  PricePoint,
  RuleEntry,
  RuleHeading,
  RuleHit,
  RuleKind,
  RuleLookup,
  RuleRef,
  Ruling,
  RulesResponse,
  RulesSection,
  RulesSource,
  SubtypeGroup,
} from './generated'

/** A page of cards plus pagination cursors. */
export type CardPage = Page<Card>

/** A page of drop groups — `total`/pagination count *drops*, not cards. */
export type DropGroupPage = Page<DropGroup>

/** A page of sub-type groups — `total`/pagination count *sub-types*, not cards. */
export type SubtypeGroupPage = Page<SubtypeGroup>

/** The first rows of a card search plus whether more matched — the listing's own first
 * page without its `total` (the universal search's group shape). */
export type CardPreview = SearchGroup<Card>

export type ImageSize = 'small' | 'normal' | 'large' | 'png' | 'art_crop'

export interface CardListParams {
  page?: number
  pageSize?: number
  q?: string
  /** Set-cards only: span the set's whole group (root + related sub-sets). */
  includeRelated?: boolean
  /** Sort field: `number`/`name`/`rarity`/`released`/`cmc`/`price`. */
  sort?: string
  /** Sort direction: `asc`/`desc`. */
  dir?: string
  /** All-cards endpoint only: restrict to printings whose name matches this exactly
   * (the quick-add "pick a printing of this name" step). Ignored by the set-cards
   * endpoint. */
  name?: string
  /** By-drop endpoint only: narrow to the drops whose curated title matches this
   * (case-insensitive substring) — the by-drop view's "filter drops by name" box. */
  drop?: string
}

function cardQuery(params: CardListParams = {}): string {
  return listQuery(params)
}

export function listGames(): Promise<{ data: Game[] }> {
  return request<{ data: Game[] }>('/api/games')
}

export function gameStatus(game: string): Promise<IngestStatus> {
  return request<IngestStatus>(`/api/games/${encodeURIComponent(game)}/status`)
}

export function listSets(game: string, signal?: AbortSignal): Promise<{ data: CardSet[] }> {
  return request<{ data: CardSet[] }>(`/api/games/${encodeURIComponent(game)}/sets`, { signal })
}

export function getSet(game: string, code: string): Promise<CardSet> {
  return request<CardSet>(`/api/games/${encodeURIComponent(game)}/sets/${encodeURIComponent(code)}`)
}

export function listSetCards(
  game: string,
  code: string,
  params?: CardListParams,
  signal?: AbortSignal,
): Promise<CardPage> {
  const g = encodeURIComponent(game)
  const c = encodeURIComponent(code)
  return request<CardPage>(`/api/games/${g}/sets/${c}/cards${cardQuery(params)}`, { signal })
}

export function listCards(
  game: string,
  params?: CardListParams,
  signal?: AbortSignal,
): Promise<CardPage> {
  return request<CardPage>(`/api/games/${encodeURIComponent(game)}/cards${cardQuery(params)}`, {
    signal,
  })
}

/** The preview's params: the listing's filter + sort vocabulary, capped by `limit` (the
 * API clamps it to 1–25, default 8) instead of paged. */
export interface CardPreviewParams {
  q?: string
  /** Restrict to printings whose name matches this exactly (see `CardListParams.name`). */
  name?: string
  sort?: string
  dir?: string
  limit?: number
}

/** The preview URL for a game + params (pinned by `api.spec.ts`; the query string rides
 * the shared `listQuery` encoder). */
export function cardPreviewPath(game: string, params: CardPreviewParams = {}): string {
  return `/api/games/${encodeURIComponent(game)}/cards/preview${listQuery(params)}`
}

/**
 * The first `limit` rows of a card search, without the listing's `total`.
 *
 * A `Page`'s `total` costs the API a second full pass over the filter (a `COUNT(*)`), which
 * a surface showing a handful of cards never reads — so this is the same query as
 * `listCards` (same `q`/`sort`/`dir`, same rows in the same order) answered as a
 * `SearchGroup`: `has_more` from one row of over-fetch, no count. Use `listCards` when the
 * total, or a second page, is actually shown.
 */
export function previewCards(
  game: string,
  params?: CardPreviewParams,
  signal?: AbortSignal,
): Promise<CardPreview> {
  return request<CardPreview>(cardPreviewPath(game, params), { signal })
}

// ---------- Card search export (public, plain text) ----------

/**
 * The plain-text shape a card-search export produces.
 *
 * `text` is `1 Name (SET) 123` per printing — the lingua franca every deck site (and
 * this app's own importers) accepts on paste. `names` is bare card names, de-duplicated
 * across printings, for a spreadsheet or another search box.
 */
export type CardExportFormat = 'text' | 'names'

/**
 * Result count past which the export menu warns that a download will take a while.
 *
 * Purely a UI threshold — exports are uncapped and streamed, so nothing enforces this and
 * it mirrors no server constant. It exists because a visitor who asks for fifty thousand
 * cards should be told that's what they're getting before the browser sits there.
 */
export const LARGE_EXPORT_CARDS = 5_000

/** The export params a search view can carry — a subset of {@link CardListParams}
 * (no paging: an export is the whole result set, uncapped and streamed). */
export interface CardExportParams {
  q?: string
  /** Holdings (collection / wish-list) exports only: the `?set=` scope. The catalog
   * exports scope by path segment instead, so they never pass it. */
  set?: string
  sort?: string
  dir?: string
  includeRelated?: boolean
  format?: CardExportFormat
  /** Holdings exports only (issue #677): the copy-count filter the browse grid is showing —
   * `min_copies` / `max_copies` bounds read through `finish`, so the file matches the rows on
   * screen. The catalog exports have no held counts to bound, so they never pass them. */
  minCopies?: number
  maxCopies?: number
  finish?: HoldingFinish
  /** Holdings exports only: the "leaving Standard" filter the browse grid is showing. */
  leavingStandard?: boolean
}

/** Build a card export's query string. Shared with the collection / wish-list card
 * exports (`makeHoldingApi`), which take the same params plus the `set` scope. */
export function cardExportQuery(params: CardExportParams = {}): string {
  const search = new URLSearchParams()
  if (params.q) search.set('q', params.q)
  if (params.set) search.set('set', params.set)
  if (params.sort) search.set('sort', params.sort)
  if (params.dir) search.set('dir', params.dir)
  if (params.includeRelated) search.set('include_related', 'true')
  // A copy bound of 0 is meaningful, so guard on presence rather than truthiness.
  if (params.minCopies != null) search.set('min_copies', String(params.minCopies))
  if (params.maxCopies != null) search.set('max_copies', String(params.maxCopies))
  if (params.finish && params.finish !== 'any') search.set('finish', params.finish)
  if (params.leavingStandard) search.set('leaving_standard', 'true')
  // `text` is the server default, so only a non-default shape needs stating.
  if (params.format && params.format !== 'text') search.set('format', params.format)
  const qs = search.toString()
  return qs ? `?${qs}` : ''
}

/** Relative `/api/games/{game}/cards/export` path for the all-cards search. */
export function cardExportPath(game: string, params?: CardExportParams): string {
  return `/api/games/${encodeURIComponent(game)}/cards/export${cardExportQuery(params)}`
}

/** Relative `/api/games/{game}/sets/{code}/cards/export` path for a set's card search. */
export function setCardExportPath(game: string, code: string, params?: CardExportParams): string {
  const g = encodeURIComponent(game)
  const c = encodeURIComponent(code)
  return `/api/games/${g}/sets/${c}/cards/export${cardExportQuery(params)}`
}

/** Download the all-cards search's whole result set as a `.txt` file. A public
 * catalog read, so no token — unlike the collection and deck exports. */
export function exportCards(game: string, params?: CardExportParams): Promise<Blob> {
  return requestBlob(cardExportPath(game, params))
}

/** Download a set's card search's whole result set as a `.txt` file. */
export function exportSetCards(
  game: string,
  code: string,
  params?: CardExportParams,
): Promise<Blob> {
  return requestBlob(setCardExportPath(game, code, params))
}

/** How many name hints the quick-add box requests (the server also caps this). */
export const CARD_NAME_SUGGESTION_LIMIT = 10

/** Relative `/api/games/{game}/card-names` path for the quick-add autocomplete. */
export function cardNamesPath(game: string, q: string, limit = CARD_NAME_SUGGESTION_LIMIT): string {
  const search = new URLSearchParams({ q, limit: String(limit) })
  return `/api/games/${encodeURIComponent(game)}/card-names?${search.toString()}`
}

/** Distinct card names matching `q` (one hint per unique name) for the collection
 * quick-add box; empty when `q` is blank. */
export function getCardNames(
  game: string,
  q: string,
  limit = CARD_NAME_SUGGESTION_LIMIT,
): Promise<{ data: string[] }> {
  return request<{ data: string[] }>(cardNamesPath(game, q, limit))
}

/** The two Tagger tag vocabularies (issues #140 / #760): `art` labels what a card's
 * **artwork** depicts (keyed by illustration, filtered with `art:`); `oracle` — "function
 * tags" in the UI — labels what a card **does** (keyed by oracle id, filtered with
 * `otag:`). Both share one route shape and one entry shape, so every client function
 * below takes the kind rather than being written twice. */
export type TagKind = 'art' | 'oracle'

/** One tag in either vocabulary. The two wire types are the same shape; they differ only
 * in what `count` counts (artworks for `art`, cards for `oracle`). */
export type TagEntry = ArtTagEntry | OracleTagEntry

/** The route segment each kind's endpoints live under. */
const TAG_ROUTE: Record<TagKind, string> = { art: 'art-tags', oracle: 'oracle-tags' }

/** How many tag hints the advanced-search autocomplete requests. */
export const TAG_SUGGESTION_LIMIT = 10

/** Relative `/api/games/{game}/{art,oracle}-tags` path — with `q` for autocomplete
 * matches, without for the full tag list (the tag-browser payload). */
export function tagsPath(
  kind: TagKind,
  game: string,
  q?: string,
  limit = TAG_SUGGESTION_LIMIT,
): string {
  const base = `/api/games/${encodeURIComponent(game)}/${TAG_ROUTE[kind]}`
  if (q == null) return base
  const search = new URLSearchParams({ q, limit: String(limit) })
  return `${base}?${search.toString()}`
}

/** Tags usable with the kind's search filter (`art:` / `otag:`): matches for `q`
 * (starts-with ranked first), or the game's whole tag vocabulary when `q` is omitted. */
export function getTags(
  kind: TagKind,
  game: string,
  q?: string,
  limit = TAG_SUGGESTION_LIMIT,
): Promise<{ data: TagEntry[] }> {
  return request<{ data: TagEntry[] }>(tagsPath(kind, game, q, limit))
}

/** How the tag browser orders a vocabulary: by how many cards / artworks carry a tag, or by
 * name (slug order). */
export type TagBrowseSort = 'count' | 'name'

/** One page of a tag vocabulary in browse mode. `sort` is always sent — without any browse
 * parameter the endpoint answers the legacy unpaged `{ data }` list instead. */
export interface TagBrowseParams {
  sort: TagBrowseSort
  dir: 'asc' | 'desc'
  /** 1-based. */
  page: number
  pageSize: number
  /** Case-insensitive substring of the slug or label; blank = every tag. */
  q?: string
}

/** Relative path of one browse-mode page of the kind's vocabulary. */
export function tagBrowsePath(kind: TagKind, game: string, params: TagBrowseParams): string {
  const search = new URLSearchParams({
    sort: params.sort,
    dir: params.dir,
    page: String(params.page),
    page_size: String(params.pageSize),
  })
  const q = params.q?.trim()
  if (q) search.set('q', q)
  return `/api/games/${encodeURIComponent(game)}/${TAG_ROUTE[kind]}?${search.toString()}`
}

/** One page of the kind's tag vocabulary, sorted and optionally filtered — the tag browser. */
export function browseTags(
  kind: TagKind,
  game: string,
  params: TagBrowseParams,
  signal?: AbortSignal,
): Promise<Page<TagEntry>> {
  return request<Page<TagEntry>>(tagBrowsePath(kind, game, params), { signal })
}

/** The game's whole rules-keyword glossary — every keyword ability, keyword action and
 * ability word, name-ordered, each with an explanation and the slug of its glossary
 * page. A small static payload (it only changes with an API release), so callers cache
 * it for the session and share one fetch between the card-text tooltips and the
 * `/keywords` pages. */
export function getKeywords(game: string): Promise<{ data: KeywordEntry[] }> {
  return request<{ data: KeywordEntry[] }>(`/api/games/${encodeURIComponent(game)}/keywords`)
}

/** A game's Comprehensive Rules: always the table of contents (sections → three-digit
 * rules), the effective date and the attribution; with `q`, the ranked hits too (`limit`
 * defaults to 10 server-side, max 50). Static per deploy — the text is vendored. A blank
 * `q` is left off, so the contents-only call has one URL (one cache entry). */
export function getRules(
  game: string,
  params: { q?: string; limit?: number } = {},
  signal?: AbortSignal,
): Promise<RulesResponse> {
  const search = new URLSearchParams()
  const q = params.q?.trim()
  if (q) search.set('q', q)
  if (q && params.limit) search.set('limit', String(params.limit))
  const qs = search.toString()
  return request<RulesResponse>(
    `/api/games/${encodeURIComponent(game)}/rules${qs ? `?${qs}` : ''}`,
    { signal },
  )
}

/** One Comprehensive Rules entry by number (`7`, `702`, `702.19`, `702.19b`): the entry, its
 * ancestors, previous/next in document order and its children. 404 for a number the rules
 * don't have. */
export function getRule(game: string, number: string, signal?: AbortSignal): Promise<RuleLookup> {
  return request<RuleLookup>(
    `/api/games/${encodeURIComponent(game)}/rules/${encodeURIComponent(number)}`,
    { signal },
  )
}

/** Page size for exact-name printing discovery. The picker loads further pages on
 * demand, so basic lands and other names with more than 200 printings stay reachable. */
export const MAX_PRINTINGS = 200

/** One page of an exact card `name`'s printings, newest first. Reuses the all-cards
 * endpoint's exact-name filter, so no card id is needed. */
export function getCardPrintingsByName(
  game: string,
  name: string,
  page = 1,
  signal?: AbortSignal,
): Promise<CardPage> {
  return listCards(
    game,
    {
      page,
      name,
      pageSize: MAX_PRINTINGS,
      sort: 'released',
      dir: 'desc',
    },
    signal,
  )
}

/** Browse a drop-grouped set (e.g. Secret Lair) broken into named drops,
 * paginated by drop. Only valid for sets where `CardSet.has_drops` is true.
 * `q` narrows the cards within each drop; `drop` narrows the drops by title. */
export function listSetDrops(
  game: string,
  code: string,
  params?: Pick<CardListParams, 'page' | 'pageSize' | 'q' | 'drop'>,
  signal?: AbortSignal,
): Promise<DropGroupPage> {
  const g = encodeURIComponent(game)
  const c = encodeURIComponent(code)
  return request<DropGroupPage>(`/api/games/${g}/sets/${c}/drops${cardQuery(params)}`, { signal })
}

/** Browse any set grouped by card sub-type (treatment: Borderless, Showcase, …),
 * paginated by sub-type. The SPA gates this on `CardSet.has_subtypes`; `q` narrows the
 * cards within each sub-type. */
export function listSetSubtypes(
  game: string,
  code: string,
  params?: Pick<CardListParams, 'page' | 'pageSize' | 'q'>,
  signal?: AbortSignal,
): Promise<SubtypeGroupPage> {
  const g = encodeURIComponent(game)
  const c = encodeURIComponent(code)
  return request<SubtypeGroupPage>(`/api/games/${g}/sets/${c}/subtypes${cardQuery(params)}`, {
    signal,
  })
}

/**
 * What a card-detail consumer actually holds: the full [`CardDetail`] once the single-card
 * route answers, or — while a cache-miss deep link (or a just-opened grid modal) is still
 * pending — the grid tile the query was seeded from, which is a plain [`Card`] and carries
 * **none** of the detail-only fields. So every detail-only read must tolerate `undefined`;
 * the shared `Card` half is always there, which is why components taking a `Card`
 * (CollectionControls, CardPriceSummary, …) keep working unchanged.
 */
export type CardDetailOrTile = Card & Partial<Omit<CardDetail, keyof Card>>

/** One card's full detail — the shared `Card` fields plus the print/collector details
 * only this route carries (artist, flavour text, finishes, frame, Reserved List, …). */
export function getCard(game: string, id: string): Promise<CardDetail> {
  return request<CardDetail>(
    `/api/games/${encodeURIComponent(game)}/cards/${encodeURIComponent(id)}`,
  )
}

/** A card's other printings (every card sharing its gameplay identity/oracle id),
 * newest printing first. Empty when the card has no other printings. */
export function getCardPrints(game: string, id: string): Promise<{ data: Card[] }> {
  const g = encodeURIComponent(game)
  const i = encodeURIComponent(id)
  return request<{ data: Card[] }>(`/api/games/${g}/cards/${i}/prints`)
}

/** A card's rulings ("Notes and Rules Information"), oldest first — official
 * clarifications keyed by the card's gameplay identity (oracle id), so every printing
 * returns the same list. Empty when the card has no rulings. */
export function getCardRulings(game: string, id: string): Promise<{ data: Ruling[] }> {
  const g = encodeURIComponent(game)
  const i = encodeURIComponent(id)
  return request<{ data: Ruling[] }>(`/api/games/${g}/cards/${i}/rulings`)
}

/** The Commander Spellbook combos this card is a piece of, most-played first (issue #683).
 * Keyed by the card's gameplay identity (oracle id), so every printing returns the same
 * list; `combos` is capped at 50 while `total` stays exact, and `source`/`source_url` carry
 * the attribution the source's terms ask for. Empty when the card is in no combo — or when
 * no combo data has been synced. */
export function getCardCombos(game: string, id: string): Promise<CardCombos> {
  const g = encodeURIComponent(game)
  const i = encodeURIComponent(id)
  return request<CardCombos>(`/api/games/${g}/cards/${i}/combos`)
}

/** The Tagger tags of one kind on a card, most specific first (rarest tag first).
 * `art` keys on the card's **artwork** (every printing of the same painting returns the
 * same list; `count` is artworks); `oracle` keys on the card's gameplay identity (every
 * printing returns the same list; `count` is cards). Either list is hierarchy-expanded
 * exactly like its search filter: a `squirrel` artwork also carries `rodent`, `animal`, …
 * Empty when the card carries no tags of that kind. */
export function getCardTags(
  kind: TagKind,
  game: string,
  id: string,
): Promise<{ data: TagEntry[] }> {
  const g = encodeURIComponent(game)
  const i = encodeURIComponent(id)
  return request<{ data: TagEntry[] }>(`/api/games/${g}/cards/${i}/${TAG_ROUTE[kind]}`)
}

/**
 * Window + resolution for the price-history chart. Longer ranges are downsampled
 * server-side to a coarser resolution; omitting it returns the full daily series.
 */
export type PriceRange = '7d' | '30d' | '1y' | '2y' | '3y' | 'all'

/**
 * Relative `/api/...` path for a card's price history, with an optional `range`.
 * Returns a path (not an absolute URL) — `request()` prepends the API origin, so
 * this must not include it (unlike `cardImageUrl`, which is used as a bare `src`).
 */
export function priceHistoryPath(game: string, id: string, range?: PriceRange): string {
  const g = encodeURIComponent(game)
  const i = encodeURIComponent(id)
  const qs = range ? `?range=${encodeURIComponent(range)}` : ''
  return `/api/games/${g}/cards/${i}/prices${qs}`
}

/** Price history for a card, oldest first (empty array if no rows recorded yet). */
export function getPriceHistory(
  game: string,
  id: string,
  range?: PriceRange,
): Promise<{ data: PricePoint[] }> {
  return request<{ data: PricePoint[] }>(priceHistoryPath(game, id, range))
}

/** URL of the caching proxy for a set's SVG icon, for `<img src>`. */
export function setIconUrl(game: string, code: string): string {
  const g = encodeURIComponent(game)
  const c = encodeURIComponent(code)
  return `${API_URL}/api/games/${g}/sets/${c}/icon`
}

/** URL of the caching image proxy for a card (and optional face), for `<img src>`. */
export function cardImageUrl(
  game: string,
  id: string,
  size: ImageSize = 'normal',
  face?: number,
): string {
  const g = encodeURIComponent(game)
  const i = encodeURIComponent(id)
  const faceParam = face === undefined ? '' : `&face=${face}`
  return `${API_URL}/api/games/${g}/cards/${i}/image?size=${size}${faceParam}`
}
