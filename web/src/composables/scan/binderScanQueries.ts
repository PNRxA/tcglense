import { computed, type Ref } from 'vue'
import { useQueryClient } from '@tanstack/vue-query'
import {
  adjustCollectionEntry,
  getBinder,
  type BinderDetail,
  type CollectionQuantities,
  type PlaceBinderCardsRequest,
  type PlaceBinderCardsResponse,
} from '@/lib/api'
import { placeBinderCardsWith } from '@/lib/api/binderScan'
import { invalidateBinders } from '@/composables/binderQueries'
import { invalidateCollectionData } from '@/composables/useCollection'
import { useAuthedMutation, useAuthedQuery } from '@/lib/queries'
import { useAuthStore } from '@/stores/auth'

// The binder server state the scan page needs beyond `binderQueries.ts`: the destination
// binder's detail behind an `enabled` gate (the page reads it only while a binder is the
// target), a placement that carries `reserved_only`, a fresh read for the write/undo paths, and
// the collection take-back Undo runs for copies a placement added. Every key and invalidation
// is the binder page's own (`['binder', game, id]`, `invalidateBinders`), so the scan page and
// the binder page stay one cache.

/** The destination binder's detail — the same `['binder', game, id]` entry `useBinderQuery`
 * reads, gated on `enabled` (a binder is the destination). */
export function useScanBinderQuery(
  game: Ref<string>,
  binderId: Ref<number>,
  enabled: Ref<boolean>,
) {
  const options = {
    queryKey: ['binder', game, binderId],
    queryFn: (token: string) => getBinder(token, game.value, binderId.value),
    enabled: computed(() => enabled.value && binderId.value > 0),
    staleTime: 0,
  }
  return useAuthedQuery<BinderDetail>(options)
}

/** Read one binder through the cache — `staleTime` 0 for an Undo that must see the slots as
 * they are now; the write path accepts the copy its own last write seeded. */
export function useFetchBinder() {
  const qc = useQueryClient()
  const auth = useAuthStore()
  return (game: string, binderId: number, staleTime = 0) =>
    qc.fetchQuery({
      queryKey: ['binder', game, binderId],
      queryFn: () => auth.authFetch((token) => getBinder(token, game, binderId)),
      staleTime,
      meta: { authed: true },
    })
}

export interface ScanPlaceVars {
  game: string
  binderId: number
  body: PlaceBinderCardsRequest
}

/** Place copies — `usePlaceBinderCardsMutation`'s invalidation (the detail seeded from the
 * answer, every other binder stale, the collection's own when copies were added). */
export function useScanPlaceMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, vars: ScanPlaceVars) =>
      placeBinderCardsWith(token, vars.game, vars.binderId, vars.body),
    onSuccess: (res: PlaceBinderCardsResponse, vars: ScanPlaceVars) => {
      invalidateBinders(qc, vars.game, { detail: res.binder, otherDetails: true })
      if (res.added_to_collection > 0) {
        invalidateCollectionData(qc, vars.game, { seededBinderId: res.binder.id })
      }
    },
  }
  return useAuthedMutation(options)
}

export interface TakeBackVars {
  game: string
  id: string
  /** Copies to take back out of the collection (positive counts). */
  counts: CollectionQuantities
}

/** Take copies back out of the collection — the additive adjust (saturating at zero), the
 * Undo of a placement that added them. Runs the collection's own invalidation, which marks the
 * binder details stale too (their missing flags read the collection). */
export function useTakeBackCollectionCopiesMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, vars: TakeBackVars) =>
      adjustCollectionEntry(token, vars.game, vars.id, {
        quantity_delta: -vars.counts.quantity,
        foil_quantity_delta: -vars.counts.foil_quantity,
      }),
    onSettled: (_d: CollectionQuantities | undefined, _e: unknown, vars: TakeBackVars) =>
      invalidateCollectionData(qc, vars.game, { entryId: vars.id }),
  }
  return useAuthedMutation(options)
}
