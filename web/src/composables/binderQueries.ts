import { useQuery, useQueryClient, type QueryClient } from '@tanstack/vue-query'
import type { Ref } from 'vue'
import {
  createBinder,
  deleteBinder,
  getBinder,
  getBinders,
  getBindersContaining,
  getPublicBinder,
  getPublicBinders,
  moveBinderCard,
  placeBinderCards,
  removeBinderCard,
  updateBinder,
  type ApiError,
  type Binder,
  type BinderDetail,
  type CardBinderRef,
  type CreateBinderRequest,
  type PlaceBinderCardItem,
  type PlaceBinderCardsResponse,
  type UpdateBinderRequest,
} from '@/lib/api'
import { invalidateCollectionData } from '@/composables/useCollection'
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

/** One binder's detail. Its `missing_from_collection` flags read the collection, which is
 * edited on other pages without knowing about binders — so it revalidates on every mount
 * (`staleTime: 0`) rather than coupling the shared collection engine to binders. */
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
 */
export function invalidateBinders(
  qc: QueryClient,
  game: string,
  opts: { detail?: BinderDetail; otherDetails?: boolean } = {},
) {
  const { detail, otherDetails } = opts
  if (detail) qc.setQueryData(['binder', game, detail.id], detail)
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
}

// ----- Writes -----

export function useCreateBinderMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, vars: { game: string; body: CreateBinderRequest }) =>
      createBinder(token, vars.game, vars.body),
    onSuccess: (detail: BinderDetail, vars: { game: string }) =>
      invalidateBinders(qc, vars.game, { detail }),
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
      if (res.added_to_collection > 0) invalidateCollectionData(qc, vars.game)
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
