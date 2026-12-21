import { useQuery, useQueryClient, type QueryClient } from '@tanstack/vue-query'
import { computed, type Ref } from 'vue'
import {
  addBinderGapsToWishlist,
  arrangeBinder,
  clearBinderReservation,
  clearBinderReservations,
  createBinder,
  deleteBinder,
  fillBinderReservations,
  getBinder,
  getBinders,
  getBindersContaining,
  getPublicBinder,
  getPublicBinders,
  importIntoBinder,
  moveBinderCard,
  placeBinderCards,
  previewBinderImport,
  removeBinderCard,
  reserveBinderSlots,
  updateBinder,
  type ApiError,
  type ArrangeBinderRequest,
  type ArrangeBinderResponse,
  type Binder,
  type BinderDetail,
  type BinderGapsToWishlistResponse,
  type BinderImportPlan,
  type CardBinderRef,
  type CreateBinderRequest,
  type FillBinderReservationsResponse,
  type ImportBinderRequest,
  type ImportBinderResponse,
  type PlaceBinderCardItem,
  type PlaceBinderCardsResponse,
  type PreviewBinderImportRequest,
  type ReserveBinderSlotItem,
  type ReserveBinderSlotsResponse,
  type UpdateBinderRequest,
} from '@/lib/api'
import { invalidateCollectionData } from '@/composables/useCollection'
import { invalidateWishlistData } from '@/composables/useWishlist'
import { useAuthedMutation, useAuthedQuery } from '@/lib/queries'

// ---------- Binder query + mutation composables ----------
//
// Binders are a per-user container surface like decks, so they mirror `useDecks.ts`'s idioms
// rather than the holdings factory: every authed key family starts with `binder` (so
// `useAuthCacheReset` drops it on an identity change, `setQueryData`-seeded entries included),
// reactive params ride INSIDE the key as refs, and each option object is an intermediate
// variable so TanStack's deep option types don't trip excess-property checks through the
// `useAuthed*` wrappers. Every slot write answers the binder as it now stands, which is
// written straight into the detail cache.

// ----- Reads -----

/** The signed-in user's binders for a game, newest edit first. */
export function useBindersQuery(game: Ref<string>) {
  const options = {
    queryKey: ['binders', game],
    queryFn: (token: string) => getBinders(token, game.value),
    staleTime: 30_000,
  }
  return useAuthedQuery<{ data: Binder[] }>(options)
}

/** One binder's detail. Its `missing_from_collection` flags and gap `fill_copy`s read the
 * collection, so an in-app collection card write marks the whole family stale
 * (`holdingQueries.ts`' collection invalidation — the card modal edits the collection with
 * this page open). It still revalidates on every mount (`staleTime: 0`) for the writes the
 * SPA can't see: another tab, the API, MCP. */
export function useBinderQuery(game: Ref<string>, binderId: Ref<number>) {
  const options = {
    queryKey: ['binder', game, binderId],
    queryFn: (token: string) => getBinder(token, game.value, binderId.value),
    staleTime: 0,
  }
  return useAuthedQuery<BinderDetail>(options)
}

/** The caller's binders holding this exact printing — the card page's "In your binders". */
export function useBindersContainingQuery(game: Ref<string>, id: Ref<string>) {
  const options = {
    queryKey: ['binder-containing', game, id],
    queryFn: (token: string) => getBindersContaining(token, game.value, id.value),
    staleTime: 30_000,
  }
  return useAuthedQuery<{ data: CardBinderRef[] }>(options)
}

/** The dry run of a set/product import — what it would place, reserve and add, and whether it
 * fits. Enabled only while `body` is non-null (a source is chosen and the form is on show). Its
 * answer moves with the collection and with every binder write (`invalidateBinders` marks it
 * stale), so it is held only briefly. */
export function useBinderImportPreviewQuery(
  game: Ref<string>,
  body: Readonly<Ref<PreviewBinderImportRequest | null>>,
) {
  const options = {
    queryKey: ['binder-import-preview', game, body],
    queryFn: (token: string) => previewBinderImport(token, game.value, body.value!),
    enabled: computed(() => body.value != null),
    staleTime: 10_000,
    retry: false,
  }
  return useAuthedQuery<BinderImportPlan>(options)
}

/** A user's public binders, by handle (token-less, CDN-cacheable). A 404 — nothing public —
 * is terminal and expected, so no retry. */
export function usePublicBindersQuery(handle: Ref<string>) {
  return useQuery<{ data: Binder[] }, ApiError>({
    queryKey: ['public-binders', handle],
    queryFn: () => getPublicBinders(handle.value),
    retry: false,
    staleTime: 60_000,
  })
}

/** One public binder by handle + id. */
export function usePublicBinderQuery(handle: Ref<string>, binderId: Ref<number>) {
  return useQuery<BinderDetail, ApiError>({
    queryKey: ['public-binder', handle, binderId],
    queryFn: () => getPublicBinder(handle.value, binderId.value),
    retry: false,
    staleTime: 60_000,
  })
}

// ----- Invalidation -----

/**
 * After a binder write: refresh the game's binder list (counts, value, previews), the card
 * pages' "In your binders" lookups, and the public mirrors. With `detail`, seed that binder's
 * detail from the write's answer; with `otherDetails`, also mark every OTHER binder of the
 * game stale — a linked binder's "not in collection" flags are judged across all the owner's
 * linked binders, so a placement or removal in one can move them in another.
 *
 * The seed first cancels any in-flight fetch of that detail (exact key — other binders'
 * fetches run on): `setQueryData` alone doesn't stop one, so an older GET (the page's mount
 * revalidation, a card-modal collection write's refetch) could land after the write's answer
 * and put the binder back as it stood before it. TanStack's cancel is synchronous and reverts
 * the query to its pre-fetch state, which the seed then replaces — data fresh, not
 * invalidated, no error surfaced. A write that also added to the collection passes this
 * binder as `seededBinderId` to `invalidateCollectionData`, which would otherwise refetch the
 * detail just seeded (vue-query runs that refetch a tick later, after any seed).
 */
export function invalidateBinders(
  qc: QueryClient,
  game: string,
  opts: { detail?: BinderDetail; otherDetails?: boolean } = {},
) {
  const { detail, otherDetails } = opts
  if (detail) {
    const key = ['binder', game, detail.id]
    void qc.cancelQueries({ queryKey: key, exact: true })
    qc.setQueryData(key, detail)
  }
  if (otherDetails) {
    qc.invalidateQueries({
      queryKey: ['binder', game],
      predicate: (query) => !detail || query.queryKey[2] !== detail.id,
    })
  }
  qc.invalidateQueries({ queryKey: ['binders', game] })
  qc.invalidateQueries({ queryKey: ['binder-containing', game] })
  qc.invalidateQueries({ queryKey: ['public-binders'] })
  qc.invalidateQueries({ queryKey: ['public-binder'] })
  // Free copies, the last used slot and the allocation all feed an import's dry run.
  qc.invalidateQueries({ queryKey: ['binder-import-preview', game] })
}

// ----- Writes -----

export function useCreateBinderMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, vars: { game: string; body: CreateBinderRequest }) =>
      createBinder(token, vars.game, vars.body),
    // A create that imported is a placement too: its copies join the linked allocation, and
    // an agreed `add_to_collection` may have added copies (the answer doesn't count them, so
    // the flag alone runs the collection's invalidation).
    onSuccess: (detail: BinderDetail, vars: { game: string; body: CreateBinderRequest }) => {
      invalidateBinders(qc, vars.game, { detail, otherDetails: !!vars.body.import })
      if (vars.body.import?.add_to_collection) {
        invalidateCollectionData(qc, vars.game, { seededBinderId: detail.id })
      }
    },
  }
  return useAuthedMutation(options)
}

export function useUpdateBinderMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (
      token: string,
      vars: { game: string; binderId: number; body: UpdateBinderRequest },
    ) => updateBinder(token, vars.game, vars.binderId, vars.body),
    onSuccess: (detail: BinderDetail, vars: { game: string }) =>
      invalidateBinders(qc, vars.game, { detail }),
  }
  return useAuthedMutation(options)
}

export function useDeleteBinderMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, vars: { game: string; binderId: number }) =>
      deleteBinder(token, vars.game, vars.binderId),
    onSuccess: (_d: void, vars: { game: string; binderId: number }) => {
      qc.removeQueries({ queryKey: ['binder', vars.game, vars.binderId] })
      // Its slots no longer count toward the linked allocation.
      invalidateBinders(qc, vars.game, { otherDetails: true })
    },
  }
  return useAuthedMutation(options)
}

export interface PlaceBinderCardsVars {
  game: string
  binderId: number
  items: PlaceBinderCardItem[]
  addToCollection?: boolean
}

/** Place copies. When the server added copies to the collection to cover them, the
 * collection's own invalidation runs too (grid, summary, entry counts, analytics). */
export function usePlaceBinderCardsMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, vars: PlaceBinderCardsVars) =>
      placeBinderCards(token, vars.game, vars.binderId, vars.items, vars.addToCollection),
    onSuccess: (res: PlaceBinderCardsResponse, vars: PlaceBinderCardsVars) => {
      invalidateBinders(qc, vars.game, { detail: res.binder, otherDetails: true })
      if (res.added_to_collection > 0) {
        invalidateCollectionData(qc, vars.game, { seededBinderId: res.binder.id })
      }
    },
  }
  return useAuthedMutation(options)
}

export function useRemoveBinderCardMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, vars: { game: string; binderId: number; position: number }) =>
      removeBinderCard(token, vars.game, vars.binderId, vars.position),
    onSuccess: (detail: BinderDetail, vars: { game: string }) =>
      invalidateBinders(qc, vars.game, { detail, otherDetails: true }),
  }
  return useAuthedMutation(options)
}

export function useMoveBinderCardMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (
      token: string,
      vars: { game: string; binderId: number; from: number; to: number },
    ) => moveBinderCard(token, vars.game, vars.binderId, vars.from, vars.to),
    onSuccess: (detail: BinderDetail, vars: { game: string }) =>
      invalidateBinders(qc, vars.game, { detail }),
  }
  return useAuthedMutation(options)
}

export interface ArrangeBinderVars {
  game: string
  binderId: number
  body: ArrangeBinderRequest
}

/** Rearrange the page slots (move a block, shift, remove, compact). The detail is seeded from
 * the answer; only a write that removed copies marks the other binders stale (their "not in
 * collection" flags read the linked allocation, which a move or a cleared gap never changes).
 * It never touches the collection. */
export function useArrangeBinderMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, vars: ArrangeBinderVars) =>
      arrangeBinder(token, vars.game, vars.binderId, vars.body),
    onSuccess: (res: ArrangeBinderResponse, vars: ArrangeBinderVars) =>
      invalidateBinders(qc, vars.game, { detail: res.binder, otherDetails: res.removed > 0 }),
  }
  return useAuthedMutation(options)
}

export interface ImportBinderVars {
  game: string
  binderId: number
  body: ImportBinderRequest
}

/** Import a set or a product into an existing binder — a placement like any other: the detail
 * is seeded from the answer, other binders' flags go stale, and copies the server added to the
 * collection run the collection's own invalidation. */
export function useImportBinderMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, vars: ImportBinderVars) =>
      importIntoBinder(token, vars.game, vars.binderId, vars.body),
    onSuccess: (res: ImportBinderResponse, vars: ImportBinderVars) => {
      invalidateBinders(qc, vars.game, { detail: res.binder, otherDetails: true })
      if (res.added_to_collection > 0) {
        invalidateCollectionData(qc, vars.game, { seededBinderId: res.binder.id })
      }
    },
  }
  return useAuthedMutation(options)
}

export interface ReserveBinderSlotsVars {
  game: string
  binderId: number
  items: ReserveBinderSlotItem[]
}

/** Reserve gaps by hand. Like a clear, a reservation is never a copy, so nothing outside this
 * binder's detail and list entry moves (no other binder's flags, never the collection). */
export function useReserveBinderSlotsMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, vars: ReserveBinderSlotsVars) =>
      reserveBinderSlots(token, vars.game, vars.binderId, vars.items),
    onSuccess: (res: ReserveBinderSlotsResponse, vars: ReserveBinderSlotsVars) =>
      invalidateBinders(qc, vars.game, { detail: res.binder }),
  }
  return useAuthedMutation(options)
}

/** Clear one reserved gap, or (`position` omitted) every gap. Reservations are never copies,
 * so nothing outside this binder's detail and list entry moves. */
export function useClearReservationMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, vars: { game: string; binderId: number; position?: number }) =>
      vars.position == null
        ? clearBinderReservations(token, vars.game, vars.binderId)
        : clearBinderReservation(token, vars.game, vars.binderId, vars.position),
    onSuccess: (detail: BinderDetail, vars: { game: string }) =>
      invalidateBinders(qc, vars.game, { detail }),
  }
  return useAuthedMutation(options)
}

/** Fill the binder's reserved gaps from the collection's free copies. A placement like any
 * other — the detail is seeded from the answer and every other binder's detail goes stale (its
 * copies now count toward the linked allocation) — but it never adds to the collection, so the
 * collection's own data doesn't move. */
export function useFillReservationsMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, vars: { game: string; binderId: number }) =>
      fillBinderReservations(token, vars.game, vars.binderId),
    onSuccess: (res: FillBinderReservationsResponse, vars: { game: string }) =>
      invalidateBinders(qc, vars.game, { detail: res.binder, otherDetails: true }),
  }
  return useAuthedMutation(options)
}

/** Add the binder's gaps to buy to the wish list (raise-to-at-least, so a repeat adds
 * nothing). It writes the wish list only — no binder, no collection — so the one invalidation
 * is the wish list's own (the same helper its card writes run). */
export function useAddBinderGapsToWishlistMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, vars: { game: string; binderId: number }) =>
      addBinderGapsToWishlist(token, vars.game, vars.binderId),
    onSuccess: (_res: BinderGapsToWishlistResponse, vars: { game: string }) =>
      invalidateWishlistData(qc, vars.game),
  }
  return useAuthedMutation(options)
}
