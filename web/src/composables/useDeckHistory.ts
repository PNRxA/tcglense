import { computed, ref, type Ref } from 'vue'
import { ApiError, type DeckSnapshotRestore, type DeckSnapshotSummary } from '@/lib/api'
import {
  useCreateDeckSnapshotMutation,
  useDeckSnapshotsQuery,
  useDeleteDeckSnapshotMutation,
  useRestoreDeckSnapshotMutation,
} from '@/composables/useDeckSnapshots'

// The engine behind the deck page's History panel (issue #764): the snapshot list (read only
// while the panel is open), taking one, the "what changed since" view, restore behind a
// confirmation, and delete behind a lighter inline one. Server state stays in vue-query
// (`useDeckSnapshots`); this holds only what the panel is doing right now.

/** The server's message for an `ApiError` (the 422 cap and label messages are written for a
 * person), else a generic fallback. */
function messageOf(error: unknown, fallback: string): string {
  return error instanceof ApiError ? error.message : fallback
}

export function useDeckHistory(game: Ref<string>, deckId: Ref<number>, open: Ref<boolean>) {
  const listQuery = useDeckSnapshotsQuery(game, deckId, open)
  const snapshots = computed<DeckSnapshotSummary[]>(() => listQuery.data.value?.data ?? [])

  // ----- Take -----
  const createMutation = useCreateDeckSnapshotMutation()
  const newLabel = ref('')
  const takeError = ref<string | null>(null)
  const taking = computed(() => createMutation.isPending.value)

  async function takeSnapshot() {
    takeError.value = null
    const label = newLabel.value.trim()
    try {
      await createMutation.mutateAsync({
        game: game.value,
        deckId: deckId.value,
        label: label || null,
      })
      newLabel.value = ''
    } catch (error) {
      takeError.value = messageOf(error, 'Could not take a snapshot. Please retry.')
    }
  }

  // ----- What changed since -----
  /** The snapshot whose diff the panel is showing, or null for the list. */
  const viewing = ref<DeckSnapshotSummary | null>(null)

  function showChanges(snapshot: DeckSnapshotSummary) {
    viewing.value = snapshot
  }
  function backToList() {
    viewing.value = null
  }

  // ----- Restore -----
  const restoreMutation = useRestoreDeckSnapshotMutation()
  /** The snapshot the confirmation dialog is asking about, or null when it is closed. */
  const restoreTarget = ref<DeckSnapshotSummary | null>(null)
  const restoreError = ref<string | null>(null)
  const restoreResult = ref<DeckSnapshotRestore | null>(null)
  const restoring = computed(() => restoreMutation.isPending.value)

  function requestRestore(snapshot: DeckSnapshotSummary) {
    restoreError.value = null
    restoreTarget.value = snapshot
  }

  function onRestoreOpenChange(value: boolean) {
    if (!value && !restoring.value) restoreTarget.value = null
  }

  // Set synchronously on the click: the dialog button's `:disabled="restoring"` lags it by a
  // render, and a second restore sent in that gap would take its undo snapshot of the
  // already-restored deck — leaving "Undo restore" a no-op.
  let restoreInFlight = false

  async function confirmRestore() {
    const target = restoreTarget.value
    if (!target || restoreInFlight) return
    restoreInFlight = true
    restoreError.value = null
    try {
      restoreResult.value = await restoreMutation.mutateAsync({
        game: game.value,
        deckId: deckId.value,
        snapshotId: target.id,
      })
      restoreTarget.value = null
      viewing.value = null
    } catch (error) {
      restoreError.value = messageOf(error, 'Could not restore this snapshot. Please retry.')
    } finally {
      restoreInFlight = false
    }
  }

  /** Undo the last restore: restore its automatic snapshot — through the same confirmation. */
  function undoRestore() {
    if (restoreResult.value) requestRestore(restoreResult.value.undo_snapshot)
  }

  function dismissResult() {
    restoreResult.value = null
  }

  // ----- Delete -----
  const deleteMutation = useDeleteDeckSnapshotMutation()
  /** The snapshot whose row is asking "delete?", or null. */
  const deleteTarget = ref<number | null>(null)
  const deleteError = ref<string | null>(null)
  const deleting = computed(() => deleteMutation.isPending.value)

  function requestDelete(id: number) {
    deleteError.value = null
    deleteTarget.value = id
  }
  function cancelDelete() {
    deleteTarget.value = null
  }

  async function confirmDelete() {
    const id = deleteTarget.value
    if (id == null) return
    deleteError.value = null
    try {
      await deleteMutation.mutateAsync({ game: game.value, deckId: deckId.value, snapshotId: id })
      deleteTarget.value = null
      if (viewing.value?.id === id) viewing.value = null
      // The undo offer points at a snapshot that no longer exists.
      if (restoreResult.value?.undo_snapshot.id === id) restoreResult.value = null
    } catch (error) {
      deleteError.value = messageOf(error, 'Could not delete this snapshot. Please retry.')
    }
  }

  return {
    listQuery,
    snapshots,
    newLabel,
    takeError,
    taking,
    takeSnapshot,
    viewing,
    showChanges,
    backToList,
    restoreTarget,
    restoreError,
    restoreResult,
    restoring,
    requestRestore,
    onRestoreOpenChange,
    confirmRestore,
    undoRestore,
    dismissResult,
    deleteTarget,
    deleteError,
    deleting,
    requestDelete,
    cancelDelete,
    confirmDelete,
  }
}
