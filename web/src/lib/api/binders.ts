import { request } from './client'
import type {
  ArrangeBinderRequest,
  ArrangeBinderResponse,
  Binder,
  BinderDetail,
  BinderGapsToWishlistResponse,
  BuyList,
  CardBinderRef,
  CreateBinderRequest,
  FillBinderReservationsResponse,
  ImportBinderRequest,
  ImportBinderResponse,
  BinderImportPlan,
  PlaceBinderCardItem,
  PlaceBinderCardsResponse,
  PreviewBinderImportRequest,
  ReserveBinderSlotItem,
  ReserveBinderSlotsResponse,
  UpdateBinderRequest,
} from './generated'

// ---------- Binders (per-user, authenticated) ----------
//
// A binder is a named, coloured grid of card slots — `rows` × `cols` per page — filled one
// physical copy per slot. Like decks it is a *container* surface (many per game, CRUD verbs
// the `makeHoldingApi` factory can't express), so it lives beside that factory rather than in
// it. A **linked** binder's slots are copies of the collection: a placement the collection
// can't cover answers `422` with `code: "not_in_collection"` (`BINDER_NOT_IN_COLLECTION`),
// and the caller resends with `addToCollection` once the user agrees. Every authed call takes
// an access `token`; the public (handle-addressed) reads take none.

export type {
  ArrangeBinderRequest,
  ArrangeBinderResponse,
  Binder,
  BinderDetail,
  BinderFillCopy,
  BinderGapsToWishlistResponse,
  BinderImportFill,
  BinderImportOrder,
  BinderImportPlan,
  BinderImportSource,
  BinderImportSpec,
  BinderImportStart,
  BinderReservedSlot,
  BinderPreviewCard,
  BinderSlot,
  BinderSummary,
  CardBinderRef,
  CreateBinderRequest,
  FillBinderReservationsResponse,
  ImportBinderRequest,
  ImportBinderResponse,
  MoveBinderCardRequest,
  PlaceBinderCardItem,
  PlaceBinderCardsRequest,
  PlaceBinderCardsResponse,
  PreviewBinderImportRequest,
  ReserveBinderSlotItem,
  ReserveBinderSlotsRequest,
  ReserveBinderSlotsResponse,
  UpdateBinderRequest,
} from './generated'

/** The stable `ApiError.code` of a linked-binder placement the collection can't cover. */
export const BINDER_NOT_IN_COLLECTION = 'not_in_collection'

const base = (game: string): string => `/api/binders/${encodeURIComponent(game)}`
const binderBase = (game: string, binderId: number): string => `${base(game)}/${binderId}`

/** The signed-in user's binders for a game, most-recently-updated first. */
export function getBinders(token: string, game: string): Promise<{ data: Binder[] }> {
  return request<{ data: Binder[] }>(base(game), { token })
}

/** One binder: header, summary and every filled slot by position. */
export function getBinder(token: string, game: string, binderId: number): Promise<BinderDetail> {
  return request<BinderDetail>(binderBase(game, binderId), { token })
}

/** Create a binder (`linked` is fixed from here on). Returns the new, empty detail. */
export function createBinder(
  token: string,
  game: string,
  body: CreateBinderRequest,
): Promise<BinderDetail> {
  return request<BinderDetail>(base(game), { method: 'POST', body, token })
}

/** Patch a binder's name/description/colour/shape/sharing (absent = unchanged). */
export function updateBinder(
  token: string,
  game: string,
  binderId: number,
  body: UpdateBinderRequest,
): Promise<BinderDetail> {
  return request<BinderDetail>(binderBase(game, binderId), { method: 'PATCH', body, token })
}

/** Delete a binder and its slots (the collection is never touched). */
export function deleteBinder(token: string, game: string, binderId: number): Promise<void> {
  return request<void>(binderBase(game, binderId), { method: 'DELETE', token })
}

/** Place copies into slots, all or nothing. `addToCollection` (linked binders only) adds the
 * copies the collection can't cover instead of refusing with `not_in_collection`. */
export function placeBinderCards(
  token: string,
  game: string,
  binderId: number,
  items: PlaceBinderCardItem[],
  addToCollection = false,
): Promise<PlaceBinderCardsResponse> {
  return request<PlaceBinderCardsResponse>(`${binderBase(game, binderId)}/cards`, {
    method: 'POST',
    body: addToCollection ? { items, add_to_collection: true } : { items },
    token,
  })
}

/** Empty one slot. */
export function removeBinderCard(
  token: string,
  game: string,
  binderId: number,
  position: number,
): Promise<BinderDetail> {
  return request<BinderDetail>(`${binderBase(game, binderId)}/cards/${position}`, {
    method: 'DELETE',
    token,
  })
}

/** Move the copy at `from` to `to`, swapping with the copy already there, if any. */
export function moveBinderCard(
  token: string,
  game: string,
  binderId: number,
  from: number,
  to: number,
): Promise<BinderDetail> {
  return request<BinderDetail>(`${binderBase(game, binderId)}/cards/move`, {
    method: 'POST',
    body: { from, to },
    token,
  })
}

/** Rearrange the binder's page slots in one write — a block move, a shift, a removal (with or
 * without closing up) or a compaction (`op`). The request is intent only (the positions the user
 * picked); the server lays the binder out and answers it with what moved, was removed and was
 * cleared. Page slots only: a cover position is a 422. */
export function arrangeBinder(
  token: string,
  game: string,
  binderId: number,
  body: ArrangeBinderRequest,
): Promise<ArrangeBinderResponse> {
  return request<ArrangeBinderResponse>(`${binderBase(game, binderId)}/arrange`, {
    method: 'POST',
    body,
    token,
  })
}

/** Fill the binder from a set or a sealed product's guaranteed cards, all or nothing. A linked
 * binder's `fill: "all"` the collection can't cover answers `not_in_collection` unless the
 * request carries `add_to_collection` — which only the user's explicit yes may set. */
export function importIntoBinder(
  token: string,
  game: string,
  binderId: number,
  body: ImportBinderRequest,
): Promise<ImportBinderResponse> {
  return request<ImportBinderResponse>(`${binderBase(game, binderId)}/import`, {
    method: 'POST',
    body,
    token,
  })
}

/** The dry run of an import — into an existing binder (`binder_id`) or a new empty one
 * (`linked` + `rows`/`cols`). Writes nothing. */
export function previewBinderImport(
  token: string,
  game: string,
  body: PreviewBinderImportRequest,
): Promise<BinderImportPlan> {
  return request<BinderImportPlan>(`${base(game)}/import/preview`, {
    method: 'POST',
    body,
    token,
  })
}

/** Reserve gaps by hand, all or nothing: each slot waits for its card (a filled slot is a
 * `409`; an already reserved one is re-reserved for the new card). A gap is not a copy — it
 * never touches the collection, linked binder or not. */
export function reserveBinderSlots(
  token: string,
  game: string,
  binderId: number,
  items: ReserveBinderSlotItem[],
): Promise<ReserveBinderSlotsResponse> {
  return request<ReserveBinderSlotsResponse>(`${binderBase(game, binderId)}/reservations`, {
    method: 'POST',
    body: { items },
    token,
  })
}

/** Clear one reserved gap (the slot becomes plain empty). */
export function clearBinderReservation(
  token: string,
  game: string,
  binderId: number,
  position: number,
): Promise<BinderDetail> {
  return request<BinderDetail>(`${binderBase(game, binderId)}/reservations/${position}`, {
    method: 'DELETE',
    token,
  })
}

/** Clear every reserved gap in the binder. */
export function clearBinderReservations(
  token: string,
  game: string,
  binderId: number,
): Promise<BinderDetail> {
  return request<BinderDetail>(`${binderBase(game, binderId)}/reservations`, {
    method: 'DELETE',
    token,
  })
}

/** Fill the linked binder's reserved gaps from the collection's free copies (owned, and not
 * already in one of the user's linked binders). Adds nothing to the collection; nothing
 * fillable is `filled: 0`. */
export function fillBinderReservations(
  token: string,
  game: string,
  binderId: number,
): Promise<FillBinderReservationsResponse> {
  return request<FillBinderReservationsResponse>(
    `${binderBase(game, binderId)}/reservations/fill`,
    { method: 'POST', token },
  )
}

/** "The gaps to buy": one row per printing a reserved gap waits for — minus, in a linked
 * binder, the gaps the collection can already fill (those go in through
 * {@link fillBinderReservations}) — `quantity` its gap count. The shared buy-list shape, so it
 * plugs into the stores of `lib/bulkBuy.ts` like any other shopping list. */
export function getBinderGapsBuyList(
  token: string,
  game: string,
  binderId: number,
): Promise<BuyList> {
  return request<BuyList>(`${binderBase(game, binderId)}/reservations/buy-list`, { token })
}

/** Raise the wish list to want at least each gap-to-buy's count (the same gaps as
 * {@link getBinderGapsBuyList}); only the shortfall is added, as regular copies, so a repeat
 * adds nothing. Writes the wish list only — never the binder or the collection. */
export function addBinderGapsToWishlist(
  token: string,
  game: string,
  binderId: number,
): Promise<BinderGapsToWishlistResponse> {
  return request<BinderGapsToWishlistResponse>(
    `${binderBase(game, binderId)}/reservations/wishlist`,
    { method: 'POST', token },
  )
}

/** The caller's binders holding this exact printing, for the card page. */
export function getBindersContaining(
  token: string,
  game: string,
  id: string,
): Promise<{ data: CardBinderRef[] }> {
  return request<{ data: CardBinderRef[] }>(`${base(game)}/containing/${encodeURIComponent(id)}`, {
    token,
  })
}

// ----- Public (handle-addressed, token-less) -----

const publicBase = (handle: string): string => `/api/u/${encodeURIComponent(handle)}/binders`

/** A user's public binders, across games. */
export function getPublicBinders(handle: string): Promise<{ data: Binder[] }> {
  return request<{ data: Binder[] }>(publicBase(handle))
}

/** One public binder — collection-derived fields are `null`. */
export function getPublicBinder(handle: string, binderId: number): Promise<BinderDetail> {
  return request<BinderDetail>(`${publicBase(handle)}/${binderId}`)
}
