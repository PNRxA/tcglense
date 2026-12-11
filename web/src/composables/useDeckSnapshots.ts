import { useQueryClient, type QueryClient } from '@tanstack/vue-query'
import type { MaybeRefOrGetter, Ref } from 'vue'
import {
  createDeckSnapshot,
  deleteDeckSnapshot,
  getDeckSnapshotDiff,
  getDeckSnapshots,
  restoreDeckSnapshot,
} from '@/lib/api/decks'
import type {
  ApiError,
  DeckSnapshotDiff,
  DeckSnapshotRestore,
  DeckSnapshotSummary,
} from '@/lib/api'
import { invalidateDeck } from '@/composables/useDecks'
import { useAuthedMutation, useAuthedQuery } from '@/lib/queries'

// ---------- Deck snapshot queries + mutations (issue #764) ----------
//
// Two read families, both private to the deck's owner. Both read through `useAuthedQuery`,
// which tags them `meta.authed`, so `useAuthCacheReset` (`clearAuthedQueries`) wipes them on
// an identity change — their key heads are not in `isPerUserQueryKey`'s prefix list, so that
// tag is the only thing that drops them:
//
// * `['deck-snapshots', game, deckId]` — the list. Changes only through the three snapshot
//   writes below (a restore adds its automatic undo snapshot and may prune an old one).
// * `['deck-snapshot-diff', game, deckId, snapshotId]` — "what changed since". Its other side
//   is the deck *now*, so every deck write refreshes the family through `invalidateDeck`.
//
// Both take an `enabled` so the panel reads nothing until it is opened, and the diff nothing
// until one is asked for. Option objects are intermediate variables, as in `useDecks.ts`.

/** The deck's snapshots, newest first. */
export function useDeckSnapshotsQuery(
  game: Ref<string>,
  deckId: Ref<number>,
  enabled?: MaybeRefOrGetter<boolean>,
) {
  const options = {
    queryKey: ['deck-snapshots', game, deckId],
    queryFn: (token: string) => getDeckSnapshots(token, game.value, deckId.value),
    enabled,
    staleTime: 30_000,
  }
  return useAuthedQuery<{ data: DeckSnapshotSummary[] }>(options)
}

/** What changed since one snapshot — the snapshot as `base`, the deck now as `other`. */
export function useDeckSnapshotDiffQuery(
  game: Ref<string>,
  deckId: Ref<number>,
  snapshotId: Ref<number>,
  enabled?: MaybeRefOrGetter<boolean>,
) {
  const options = {
    queryKey: ['deck-snapshot-diff', game, deckId, snapshotId],
    queryFn: (token: string) =>
      getDeckSnapshotDiff(token, game.value, deckId.value, snapshotId.value),
    enabled,
    staleTime: 30_000,
  }
  return useAuthedQuery<DeckSnapshotDiff>(options)
}

/** Refresh one deck's snapshot list. */
export function invalidateDeckSnapshots(qc: QueryClient, game: string, deckId: number) {
  qc.invalidateQueries({ queryKey: ['deck-snapshots', game, deckId] })
}

export interface DeckSnapshotVars {
  game: string
  deckId: number
}

export interface CreateDeckSnapshotVars extends DeckSnapshotVars {
  label: string | null
}

export interface DeckSnapshotIdVars extends DeckSnapshotVars {
  snapshotId: number
}

/** Take a manual snapshot. The deck itself is untouched, so only the list refreshes. */
export function useCreateDeckSnapshotMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, vars: CreateDeckSnapshotVars) =>
      createDeckSnapshot(token, vars.game, vars.deckId, vars.label),
    onSettled: (
      _d: DeckSnapshotSummary | undefined,
      _e: ApiError | null,
      vars: CreateDeckSnapshotVars,
    ) => invalidateDeckSnapshots(qc, vars.game, vars.deckId),
  }
  return useAuthedMutation<DeckSnapshotSummary, CreateDeckSnapshotVars>(options)
}

/** Restore a snapshot: the deck's cards and sections change (so the deck, its list header,
 * the analysis family and every snapshot diff refresh through `invalidateDeck`), and the list
 * gains the automatic undo snapshot. */
export function useRestoreDeckSnapshotMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, vars: DeckSnapshotIdVars) =>
      restoreDeckSnapshot(token, vars.game, vars.deckId, vars.snapshotId),
    onSettled: (
      _d: DeckSnapshotRestore | undefined,
      _e: ApiError | null,
      vars: DeckSnapshotIdVars,
    ) => {
      invalidateDeck(qc, vars.game, vars.deckId)
      invalidateDeckSnapshots(qc, vars.game, vars.deckId)
    },
  }
  return useAuthedMutation<DeckSnapshotRestore, DeckSnapshotIdVars>(options)
}

/** Delete a snapshot: the list refreshes and its diff (now a 404) leaves the cache. */
export function useDeleteDeckSnapshotMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, vars: DeckSnapshotIdVars) =>
      deleteDeckSnapshot(token, vars.game, vars.deckId, vars.snapshotId),
    onSettled: (_d: void | undefined, _e: ApiError | null, vars: DeckSnapshotIdVars) => {
      qc.removeQueries({
        queryKey: ['deck-snapshot-diff', vars.game, vars.deckId, vars.snapshotId],
      })
      invalidateDeckSnapshots(qc, vars.game, vars.deckId)
    },
  }
  return useAuthedMutation<void, DeckSnapshotIdVars>(options)
}
