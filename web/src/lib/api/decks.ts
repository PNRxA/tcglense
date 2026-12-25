import { request, requestBlob } from './client'
import type {
  BuyList,
  CardDeckRef,
  ChangeDeckCardPrintingRequest,
  CollectionAddSummary,
  CollectionQuantities,
  CreateDeckRequest,
  CreateDeckSnapshotRequest,
  Deck,
  DeckDetail,
  DeckDiff,
  DeckFolder,
  DeckFromOpeningRequest,
  DeckFromOpeningResponse,
  DeckImportRequest,
  DeckImportResponse,
  DeckSection,
  DeckSnapshotDiff,
  DeckSnapshotRestore,
  DeckSnapshotSummary,
  DeckVisibility,
  NeededCards,
  SetDeckCardRequest,
  SharedCards,
  UpdateDeckRequest,
} from './generated'

// ---------- Decks (per-user, authenticated) ----------
//
// A deck (issue #363) is a first-class, named container of cards for a game, organised
// into user-orderable *sections* (Archidekt-style categories) and, at the deck level,
// into *folders*. Unlike the collection/wish list (one implicit list per (user, game)),
// a user has many decks, so the routes nest a `{deckId}` and add CRUD verbs that the
// `makeHoldingApi` factory can't express — so this surface lives on its own (the same
// "beside the factory" shape the wishlist's sealed products use). Every authed call takes
// an access `token` (via the auth store's `authFetch`); the public reads take none.

export type {
  CardDeckPrintingRef,
  CardDeckRef,
  CollectionAddSummary,
  CreateDeckRequest,
  CreateDeckSnapshotRequest,
  Deck,
  DeckCardEntry,
  DeckCommander,
  DeckDetail,
  DeckDiff,
  DeckDiffChange,
  DeckDiffEntry,
  DeckDiffSection,
  DeckDiffSide,
  DeckDiffSummary,
  DeckFolder,
  DeckFromOpeningRequest,
  DeckFromOpeningResponse,
  DeckImportFileFormat,
  DeckImportRequest,
  DeckImportResponse,
  DeckOpeningSummary,
  DeckRotationSummary,
  DeckSection,
  DeckSnapshotDiff,
  DeckSnapshotMissingCard,
  DeckSnapshotOrigin,
  DeckSnapshotRestore,
  DeckSnapshotSummary,
  DeckVisibility,
  NeededCard,
  NeededCardDeck,
  NeededCards,
  NeededTotals,
  SetDeckCardRequest,
  SharedCard,
  SharedCardDeck,
  SharedCards,
  SharedCardsFolder,
  SharedCardsTotals,
  UpdateDeckRequest,
} from './generated'

/** How the deck "cards needed" list matches wanted cards against the collection: by
 * gameplay card across any printing (`card`, the default) or by exact printing. */
export type NeedMode = 'card' | 'printing'

/** How the needed list adds up several decks' demand for one card (issue #762): `sum` (the
 * default) wants enough copies to build every deck at once; `max` is for a player who moves
 * cards between decks — only the hungriest deck's demand counts (scoped to one deck, that
 * deck is judged on its own). */
export type NeedDemand = 'sum' | 'max'

/** Which of the caller's decks the shared-cards read compares (issue #762): every deck of
 * the game, a hand-picked list, or the decks filed in one folder. */
export type SharedCardsScope =
  | { kind: 'all' }
  | { kind: 'decks'; ids: number[] }
  | { kind: 'folder'; id: number }

const base = (game: string): string => `/api/decks/${encodeURIComponent(game)}`
const deckBase = (game: string, deckId: number): string => `${base(game)}/${deckId}`

// ----- Deck CRUD -----

/** The signed-in user's decks for a game, most-recently-updated first. */
export function getDecks(token: string, game: string): Promise<{ data: Deck[] }> {
  return request<{ data: Deck[] }>(base(game), { token })
}

/** The full detail of one deck (metadata, sections, every card, value summary). */
export function getDeck(token: string, game: string, deckId: number): Promise<DeckDetail> {
  return request<DeckDetail>(deckBase(game, deckId), { token })
}

/** Cards the caller's decks collectively need beyond their collection (issue #499), priced
 * at the printings the decks hold and at each card's cheapest printing (issue #675).
 * `mode` = `card` (any printing counts) or `printing` (exact missing printing); `deckId`
 * scopes the list to one deck — what *it* still needs, as its share of the shortfall
 * across every deck (a deck that isn't the caller's is a 404). */
export function getNeededCards(
  token: string,
  game: string,
  mode: NeedMode = 'card',
  deckId?: number | null,
  demand: NeedDemand = 'sum',
): Promise<NeededCards> {
  return request<NeededCards>(`${base(game)}/needed?${neededParams(mode, deckId, demand)}`, {
    token,
  })
}

/** The needed list's query string, shared by the list and its buy list so the two can never
 * be asked different questions. */
function neededParams(mode: NeedMode, deckId: number | null | undefined, demand: NeedDemand) {
  const params = new URLSearchParams({ mode, demand })
  if (deckId != null) params.set('deck_id', String(deckId))
  return params
}

/** The same shortfall as `getNeededCards`, as bulk-buy rows (issue #292's deck half): each
 * card's `needed` copies as the row's quantity, with the printing's TCGplayer product id,
 * never a sealed product. Same `mode` / `deckId` semantics and the same 404 for a deck that
 * isn't the caller's. The stores that turn the rows into a cart live in `lib/bulkBuy.ts`. */
export function getNeededBuyList(
  token: string,
  game: string,
  mode: NeedMode = 'card',
  deckId?: number | null,
  demand: NeedDemand = 'sum',
): Promise<BuyList> {
  const params = neededParams(mode, deckId, demand)
  return request<BuyList>(`${base(game)}/needed/buy-list?${params}`, { token })
}

/** The cards the caller holds that two or more of the chosen decks run in more copies
 * between them than the collection holds (issue #762) — "can I bring these decks to game
 * night without proxies?". Ownership is by card (any printing, regular and foil together);
 * maybeboards are skipped, sideboards count. A deck or folder that isn't the caller's is a
 * 404. */
export function getSharedCards(
  token: string,
  game: string,
  scope: SharedCardsScope = { kind: 'all' },
): Promise<SharedCards> {
  const params = new URLSearchParams()
  if (scope.kind === 'decks') params.set('deck_ids', scope.ids.join(','))
  if (scope.kind === 'folder') params.set('folder_id', String(scope.id))
  const qs = params.toString() ? `?${params}` : ''
  return request<SharedCards>(`${base(game)}/shared-cards${qs}`, { token })
}

/** The caller's decks containing a card — **any printing** of it (gameplay identity) —
 * most recently updated first, with the copies split between the deck proper and the
 * maybeboard. The card page's "in your decks" read. */
export function getDecksContaining(
  token: string,
  game: string,
  id: string,
): Promise<{ data: CardDeckRef[] }> {
  const i = encodeURIComponent(id)
  return request<{ data: CardDeckRef[] }>(`${base(game)}/containing/${i}`, { token })
}

/** Create a deck (seeded with the default sections) and return its full detail. */
export function createDeck(
  token: string,
  game: string,
  body: CreateDeckRequest,
): Promise<DeckDetail> {
  return request<DeckDetail>(base(game), { method: 'POST', body, token })
}

/** Create a new deck from a public provider link or uploaded deck-list contents. */
export function importDeck(
  token: string,
  game: string,
  body: DeckImportRequest,
): Promise<DeckImportResponse> {
  return request<DeckImportResponse>(`${base(game)}/import`, { method: 'POST', body, token })
}

/** Save a simulated sealed opening as a new deck (issue #763): the server replays the seeded
 * opening of `copies` of `product_id` — the one `openProduct` showed — into a `Pool`
 * maybeboard section beside an empty `Mainboard`. The cards are not added to the collection;
 * the response's `opening` carries the run's `note` and `caveats`. */
export function deckFromOpening(
  token: string,
  game: string,
  body: DeckFromOpeningRequest,
): Promise<DeckFromOpeningResponse> {
  return request<DeckFromOpeningResponse>(`${base(game)}/from-opening`, {
    method: 'POST',
    body,
    token,
  })
}

/** Replace a deck's editable metadata (name/description/format). */
export function updateDeck(
  token: string,
  game: string,
  deckId: number,
  body: UpdateDeckRequest,
): Promise<Deck> {
  return request<Deck>(deckBase(game, deckId), { method: 'PUT', body, token })
}

/** Delete a deck (its sections + cards cascade away). */
export function deleteDeck(token: string, game: string, deckId: number): Promise<void> {
  return request<void>(deckBase(game, deckId), { method: 'DELETE', token })
}

/** Move a deck to a folder, or `null` to loosen it. */
export function moveDeckToFolder(
  token: string,
  game: string,
  deckId: number,
  folderId: number | null,
): Promise<Deck> {
  return request<Deck>(`${deckBase(game, deckId)}/folder`, {
    method: 'PUT',
    body: { folder_id: folderId },
    token,
  })
}

/** Enable/disable public sharing for a deck (enabling needs a username first -> 409). */
export function setDeckVisibility(
  token: string,
  game: string,
  deckId: number,
  isPublic: boolean,
): Promise<DeckVisibility> {
  return request<DeckVisibility>(`${deckBase(game, deckId)}/visibility`, {
    method: 'PUT',
    body: { public: isPublic },
    token,
  })
}

/** Duplicate one of the caller's own decks (issue #674) — the same clone `copyPublicDeck`
 * makes, without publishing first. The copy is named `"<name> (copy)"`, starts private, and
 * is filed in the source's folder. Returns the new deck's list header; the page navigates to
 * it and loads the detail there. */
export function copyDeck(token: string, game: string, deckId: number): Promise<Deck> {
  return request<Deck>(`${deckBase(game, deckId)}/copy`, { method: 'POST', token })
}

/** What changed between two of the caller's decks (issue #674): per card — added, removed,
 * a different copy count, or only a different regular/foil split — deck-wide over the deck
 * proper and per section matched by name. Folded by card *name*, so a printing swap is not a
 * change and a playset split across arts is one card. A read: a read-only key may call it. */
export function getDeckDiff(
  token: string,
  game: string,
  deckId: number,
  otherId: number,
): Promise<DeckDiff> {
  return request<DeckDiff>(`${deckBase(game, deckId)}/diff/${otherId}`, { token })
}

// ----- Snapshots (issue #764) -----
//
// A snapshot freezes a deck's sections and cards; it is private (every route is the owner's
// deck first, a foreign one is 404). Up to 25 `manual` + 5 `auto` + 5 `assistant` per deck
// (the two automatic kinds each pruned oldest-first within their own budget); a restore takes
// an `auto` one of the current state first, so it can itself be undone.

const snapshotsBase = (game: string, deckId: number): string =>
  `${deckBase(game, deckId)}/snapshots`

/** The deck's snapshots, newest first, without their contents. */
export function getDeckSnapshots(
  token: string,
  game: string,
  deckId: number,
): Promise<{ data: DeckSnapshotSummary[] }> {
  return request<{ data: DeckSnapshotSummary[] }>(snapshotsBase(game, deckId), { token })
}

/** Take a manual snapshot with an optional label (trimmed, blank = none, ≤ 100 chars). `422`
 * for an oversized label or when the deck already keeps 25 manual snapshots. */
export function createDeckSnapshot(
  token: string,
  game: string,
  deckId: number,
  label: string | null,
): Promise<DeckSnapshotSummary> {
  const body: CreateDeckSnapshotRequest = { label }
  return request<DeckSnapshotSummary>(snapshotsBase(game, deckId), {
    method: 'POST',
    body,
    token,
  })
}

/** What changed since a snapshot: the deck diff with the snapshot as `base` and the deck now
 * as `other` (`added` = in the deck now, not in the snapshot), plus the snapshot's cards that
 * no longer resolve. */
export function getDeckSnapshotDiff(
  token: string,
  game: string,
  deckId: number,
  snapshotId: number,
): Promise<DeckSnapshotDiff> {
  return request<DeckSnapshotDiff>(`${snapshotsBase(game, deckId)}/${snapshotId}/diff`, { token })
}

/** Replace the deck's sections and cards with the snapshot's (name, format and description are
 * kept), after an automatic snapshot of the current state — returned as `undo_snapshot`. */
export function restoreDeckSnapshot(
  token: string,
  game: string,
  deckId: number,
  snapshotId: number,
): Promise<DeckSnapshotRestore> {
  return request<DeckSnapshotRestore>(`${snapshotsBase(game, deckId)}/${snapshotId}/restore`, {
    method: 'POST',
    body: {},
    token,
  })
}

/** Delete one snapshot (manual or automatic). The deck is untouched. */
export function deleteDeckSnapshot(
  token: string,
  game: string,
  deckId: number,
  snapshotId: number,
): Promise<void> {
  return request<void>(`${snapshotsBase(game, deckId)}/${snapshotId}`, {
    method: 'DELETE',
    token,
  })
}

// ----- Folders -----

/** The user's deck folders for a game (alphabetical), each with a deck count. */
export function getFolders(token: string, game: string): Promise<{ data: DeckFolder[] }> {
  return request<{ data: DeckFolder[] }>(`${base(game)}/folders`, { token })
}

/** Create a folder. */
export function createFolder(token: string, game: string, name: string): Promise<DeckFolder> {
  return request<DeckFolder>(`${base(game)}/folders`, { method: 'POST', body: { name }, token })
}

/** Rename a folder. */
export function updateFolder(
  token: string,
  game: string,
  folderId: number,
  name: string,
): Promise<DeckFolder> {
  return request<DeckFolder>(`${base(game)}/folders/${folderId}`, {
    method: 'PUT',
    body: { name },
    token,
  })
}

/** Delete a folder (its decks are ungrouped, not deleted). */
export function deleteFolder(token: string, game: string, folderId: number): Promise<void> {
  return request<void>(`${base(game)}/folders/${folderId}`, { method: 'DELETE', token })
}

// ----- Sections -----

/** Create a custom section (appended after the last), optionally as a maybeboard. */
export function createSection(
  token: string,
  game: string,
  deckId: number,
  name: string,
  isMaybeboard = false,
): Promise<DeckSection> {
  return request<DeckSection>(`${deckBase(game, deckId)}/sections`, {
    method: 'POST',
    body: { name, is_maybeboard: isMaybeboard },
    token,
  })
}

/** Rename, reposition, and/or flip a section's maybeboard flag (each field optional). */
export function updateSection(
  token: string,
  game: string,
  deckId: number,
  sectionId: number,
  body: { name?: string; position?: number; is_maybeboard?: boolean },
): Promise<DeckSection> {
  return request<DeckSection>(`${deckBase(game, deckId)}/sections/${sectionId}`, {
    method: 'PUT',
    body,
    token,
  })
}

/** Delete a section (its cards move to the deck's first remaining section). */
export function deleteSection(
  token: string,
  game: string,
  deckId: number,
  sectionId: number,
): Promise<void> {
  return request<void>(`${deckBase(game, deckId)}/sections/${sectionId}`, {
    method: 'DELETE',
    token,
  })
}

/** Set the display order of a deck's sections (must be exactly the deck's section ids). */
export function reorderSections(
  token: string,
  game: string,
  deckId: number,
  sectionIds: number[],
): Promise<{ data: DeckSection[] }> {
  return request<{ data: DeckSection[] }>(`${deckBase(game, deckId)}/sections/reorder`, {
    method: 'PUT',
    body: { section_ids: sectionIds },
    token,
  })
}

// ----- Deck cards -----

/** Set the absolute counts for a card in one section (both zero removes it there). */
export function setDeckCard(
  token: string,
  game: string,
  deckId: number,
  id: string,
  body: SetDeckCardRequest,
): Promise<CollectionQuantities> {
  return request<CollectionQuantities>(
    `${deckBase(game, deckId)}/cards/${encodeURIComponent(id)}`,
    { method: 'PUT', body, token },
  )
}

/** Move a card between two of the deck's sections (merging counts on a collision). */
export function moveDeckCard(
  token: string,
  game: string,
  deckId: number,
  id: string,
  fromSectionId: number,
  toSectionId: number,
): Promise<CollectionQuantities> {
  return request<CollectionQuantities>(
    `${deckBase(game, deckId)}/cards/${encodeURIComponent(id)}/move`,
    {
      method: 'PUT',
      body: { from_section_id: fromSectionId, to_section_id: toSectionId },
      token,
    },
  )
}

/** Atomically replace a card with another printing of the same gameplay card. */
export function changeDeckCardPrinting(
  token: string,
  game: string,
  deckId: number,
  id: string,
  body: ChangeDeckCardPrintingRequest,
): Promise<CollectionQuantities> {
  return request<CollectionQuantities>(
    `${deckBase(game, deckId)}/cards/${encodeURIComponent(id)}/printing`,
    { method: 'PUT', body, token },
  )
}

// ----- Collection -----

/** Add every card of one of the caller's decks to their collection, **on top of** what they
 * already own — "I bought this" (the deck proper plus its sideboard; maybeboards are skipped).
 * Additive by design: a second call records a second copy of every card, which is why the
 * button that fires it confirms first. Returns what was added. */
export function addDeckToCollection(
  token: string,
  game: string,
  deckId: number,
): Promise<CollectionAddSummary> {
  return request<CollectionAddSummary>(`${deckBase(game, deckId)}/collection`, {
    method: 'POST',
    token,
  })
}

// ----- Import/export -----

export type DeckExportFormat = 'archidekt' | 'moxfield' | 'moxfield-text'

export function deckExportPath(game: string, deckId: number, format: DeckExportFormat): string {
  return `${deckBase(game, deckId)}/export?format=${format}`
}

/** Download a deck export. File responses bypass the JSON request wrapper. */
export function exportDeckFile(
  token: string,
  game: string,
  deckId: number,
  format: DeckExportFormat,
): Promise<Blob> {
  return requestBlob(deckExportPath(game, deckId, format), token)
}

// ----- Public (unauthenticated, handle-addressed) -----

const publicBase = (handle: string): string => `/api/u/${encodeURIComponent(handle)}/decks`

/** A user's public decks (across games), by handle. Token-less; CDN-cacheable. */
export function getPublicDecks(handle: string): Promise<{ data: Deck[] }> {
  return request<{ data: Deck[] }>(publicBase(handle))
}

/** One public deck's full detail, by handle + deck id. Token-less; CDN-cacheable. */
export function getPublicDeck(handle: string, deckId: number): Promise<DeckDetail> {
  return request<DeckDetail>(`${publicBase(handle)}/${deckId}`)
}

/** Add every card of someone's public deck (by handle + deck id) to the caller's own
 * collection, on top of what they own — "I bought the singles for this list". The same
 * additive, non-idempotent write as `addDeckToCollection`, addressed like the copy. */
export function addPublicDeckToCollection(
  token: string,
  handle: string,
  deckId: number,
): Promise<CollectionAddSummary> {
  return request<CollectionAddSummary>(`${publicBase(handle)}/${deckId}/collection`, {
    method: 'POST',
    token,
  })
}

/** Copy a public deck (by handle + deck id) into the caller's own decks and return the new
 * deck's full detail (issue #502). Authed — the copy is owned by the token's user; the source
 * is read as its public view, so this is the one authenticated call the public deck page makes. */
export function copyPublicDeck(token: string, handle: string, deckId: number): Promise<DeckDetail> {
  return request<DeckDetail>(`${publicBase(handle)}/${deckId}/copy`, { method: 'POST', token })
}
