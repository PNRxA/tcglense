import { computed, toValue, type MaybeRefOrGetter, type Ref } from 'vue'
import { keepPreviousData, useQueryClient, type QueryClient } from '@tanstack/vue-query'
import {
  type ApiError,
  deleteDraft,
  getDraft,
  listDraftProducts,
  listDrafts,
  pickDraftCard,
  saveDraftDeck,
  startDraft,
  type DraftDeckResponse,
  type DraftSessionList,
  type DraftSessionView,
  type Page,
  type Product,
  type SaveDraftDeckRequest,
  type StartDraftRequest,
} from '@/lib/api'
import { invalidateDeck } from '@/composables/useDecks'
import { useAuthedMutation, useAuthedQuery } from '@/lib/queries'

// ---------- Draft-table query + mutation composables ----------
//
// Every draft route is session-only, so this is the plain authed family: `useAuthedQuery` /
// `useAuthedMutation`, keys starting with `draft` (wiped by `useAuthCacheReset` on an identity
// change through the `authed` meta tag), reactive params inside the keys as refs.
//
// A pick answers with the whole session after every bot has picked and the packs have passed,
// so the pick mutation *writes* the session key rather than refetching it — and a 409 (a
// stale tab, a lost race, a draft that finished elsewhere) refetches, because the answer the
// user needs then is whatever the table now is.

export function draftSessionKey(game: string, id: number) {
  return ['draft-session', game, id] as const
}

/** The draftable products, searchable by name. Catalog data, so it can sit a while. */
export function useDraftProductsQuery(
  game: Ref<string>,
  q: Readonly<Ref<string>>,
  page: Ref<number>,
) {
  const options = {
    queryKey: ['draft-products', game, q, page],
    queryFn: (token: string) =>
      listDraftProducts(token, game.value, { q: q.value || undefined, page: page.value }),
    staleTime: 5 * 60_000,
    placeholderData: keepPreviousData,
  }
  return useAuthedQuery<Page<Product>>(options)
}

/** The caller's drafts for a game, newest first. */
export function useDraftSessionsQuery(game: Ref<string>) {
  const options = {
    queryKey: ['draft-sessions', game],
    queryFn: (token: string) => listDrafts(token, game.value),
    staleTime: 30_000,
  }
  return useAuthedQuery<DraftSessionList>(options)
}

/** One draft. Only this tab moves it, so it stays fresh until a write says otherwise. */
export function useDraftSessionQuery(
  game: Ref<string>,
  id: Ref<number>,
  enabled?: MaybeRefOrGetter<boolean>,
) {
  const options = {
    queryKey: ['draft-session', game, id],
    queryFn: (token: string) => getDraft(token, game.value, id.value),
    enabled: computed(() => Number.isInteger(id.value) && id.value > 0 && toValue(enabled ?? true)),
    staleTime: 60_000,
  }
  return useAuthedQuery<DraftSessionView>(options)
}

/** Seed one session into the cache and refresh the list it appears in. */
function adoptDraft(qc: QueryClient, view: DraftSessionView) {
  qc.setQueryData(draftSessionKey(view.game, view.id), view)
  qc.invalidateQueries({ queryKey: ['draft-sessions', view.game] })
}

export interface StartDraftVars {
  game: string
  body: StartDraftRequest
}
export interface DraftPickVars {
  game: string
  id: number
  pickNumber: number
  index: number
}
export interface SaveDraftDeckVars {
  game: string
  id: number
  body: SaveDraftDeckRequest
}
export interface DeleteDraftVars {
  game: string
  id: number
}

export function useStartDraft() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, vars: StartDraftVars) => startDraft(token, vars.game, vars.body),
    onSuccess: (view: DraftSessionView) => adoptDraft(qc, view),
  }
  return useAuthedMutation<DraftSessionView, StartDraftVars>(options)
}

export function usePickDraftCard() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, vars: DraftPickVars) =>
      pickDraftCard(token, vars.game, vars.id, {
        pick_number: vars.pickNumber,
        index: vars.index,
      }),
    onSuccess: (view: DraftSessionView) => adoptDraft(qc, view),
    onError: (error: ApiError, vars: DraftPickVars) => {
      // Stale or finished: nothing was written, so the table as it now stands is the answer.
      if (error.status === 409) {
        qc.invalidateQueries({ queryKey: draftSessionKey(vars.game, vars.id) })
      }
    },
  }
  return useAuthedMutation<DraftSessionView, DraftPickVars>(options)
}

export function useSaveDraftDeck() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, vars: SaveDraftDeckVars) =>
      saveDraftDeck(token, vars.game, vars.id, vars.body),
    onSuccess: (result: DraftDeckResponse, vars: SaveDraftDeckVars) => {
      // The draft now names the deck it was saved as.
      qc.setQueryData<DraftSessionView>(draftSessionKey(vars.game, vars.id), (current) =>
        current ? { ...current, deck_id: result.deck.id } : current,
      )
      qc.invalidateQueries({ queryKey: ['draft-sessions', vars.game] })
      invalidateDeck(qc, vars.game, result.deck.id)
    },
  }
  return useAuthedMutation<DraftDeckResponse, SaveDraftDeckVars>(options)
}

export function useDeleteDraft() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, vars: DeleteDraftVars) => deleteDraft(token, vars.game, vars.id),
    onSuccess: (_void: void, vars: DeleteDraftVars) => {
      qc.removeQueries({ queryKey: draftSessionKey(vars.game, vars.id) })
      qc.invalidateQueries({ queryKey: ['draft-sessions', vars.game] })
    },
  }
  return useAuthedMutation<void, DeleteDraftVars>(options)
}
