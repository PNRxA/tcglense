import { computed, onBeforeUnmount, onMounted, ref, type Ref } from 'vue'
import { useRouter } from 'vue-router'
import type { BinderFormValues } from '@/components/binders/BinderFormDialog.vue'
import {
  useArrangeBinderMutation,
  useDeleteBinderMutation,
  useMoveBinderCardMutation,
  useRemoveBinderCardMutation,
  useUpdateBinderMutation,
} from '@/composables/binderQueries'
import { ApiError, type BinderDetail } from '@/lib/api'
import { movesByInsert } from '@/lib/binderArrange'
import { useBinderPreferencesStore } from '@/stores/binderPreferences'

// The owner's binder page engine, minus placement (`useBinderPlacement`, in the picker) and
// page turning (`useBinderPages`, in the spread): moving a card (pick up → land, by click or
// drag; a filled landing spot swaps — or, in the remembered insert mode, the card is lifted out
// and inserted there with the cards between shifting along, an `arrange` move of one pocket; a
// cover pocket at either end always swaps), removing one, editing the header and deleting the
// binder.

export function useBinderEditor(game: Ref<string>, binder: Ref<BinderDetail | undefined>) {
  const router = useRouter()
  const move = useMoveBinderCardMutation()
  const arrange = useArrangeBinderMutation()
  const prefs = useBinderPreferencesStore()
  const remove = useRemoveBinderCardMutation()
  const update = useUpdateBinderMutation()
  const destroy = useDeleteBinderMutation()

  /** A short failure line for the slot actions. */
  const slotError = ref('')

  // ----- Move -----
  /** The position of the card picked up, or null. */
  const moving = ref<number | null>(null)
  function pickUp(position: number) {
    slotError.value = ''
    moving.value = moving.value === position ? null : position
  }
  /** A drag picks the card up outright — never the toggle, so re-dragging the card already
   * picked up (a cancelled drag, or "Move…" then a drag) keeps move mode on. */
  function startDrag(position: number) {
    slotError.value = ''
    moving.value = position
  }
  function cancelMove() {
    moving.value = null
  }
  /** `dragend` fires on the source after any drop handler: a landed drop has already cleared
   * `moving` (and started its move); a cancelled one — released outside the binder, back on
   * its own pocket, or Escape — ends move mode here, so no stale banner is left behind. */
  function endDrag() {
    moving.value = null
  }
  async function drop(to: number) {
    const from = moving.value
    const current = binder.value
    moving.value = null
    if (from == null || !current || from === to) return
    try {
      if (movesByInsert(prefs.moveMode, from, to)) {
        const body = { op: 'move' as const, positions: [from], to }
        await arrange.mutateAsync({ game: game.value, binderId: current.id, body })
      } else {
        await move.mutateAsync({ game: game.value, binderId: current.id, from, to })
      }
    } catch (e) {
      slotError.value = e instanceof ApiError ? e.message : 'Could not move the card.'
    }
  }
  function onKey(event: KeyboardEvent) {
    if (event.key === 'Escape' && moving.value != null) cancelMove()
  }
  onMounted(() => window.addEventListener('keydown', onKey))
  onBeforeUnmount(() => window.removeEventListener('keydown', onKey))

  // ----- Remove -----
  async function removeAt(position: number) {
    const current = binder.value
    if (!current) return
    slotError.value = ''
    try {
      await remove.mutateAsync({ game: game.value, binderId: current.id, position })
    } catch (e) {
      slotError.value = e instanceof ApiError ? e.message : 'Could not remove the card.'
    }
  }

  // ----- Edit -----
  const editOpen = ref(false)
  const editError = ref('')
  function openEdit() {
    editError.value = ''
    editOpen.value = true
  }
  async function submitEdit(values: BinderFormValues) {
    const current = binder.value
    if (!current) return
    editError.value = ''
    try {
      await update.mutateAsync({
        game: game.value,
        binderId: current.id,
        body: {
          name: values.name,
          // A blank description clears it server-side.
          description: values.description,
          color: values.color,
          rows: values.rows,
          cols: values.cols,
          // Shrinking below a filled pocket is a 422 whose message names it (shown in the form).
          cover_slots: values.cover_slots,
        },
      })
      editOpen.value = false
    } catch (e) {
      editError.value = e instanceof ApiError ? e.message : 'Could not save. Please retry.'
    }
  }

  // ----- Delete -----
  const deleteOpen = ref(false)
  const deleteError = ref('')
  async function confirmDelete() {
    const current = binder.value
    if (!current || destroy.isPending.value) return
    deleteError.value = ''
    try {
      await destroy.mutateAsync({ game: game.value, binderId: current.id })
      deleteOpen.value = false
      void router.push(`/binders/${game.value}`)
    } catch (e) {
      deleteError.value = e instanceof ApiError ? e.message : 'Could not delete this binder.'
    }
  }

  return {
    slotError,
    moving,
    /** Swap or insert — the remembered mode a move lands in (the banner's toggle). */
    moveMode: computed({ get: () => prefs.moveMode, set: (m) => prefs.setMoveMode(m) }),
    pickUp,
    startDrag,
    endDrag,
    cancelMove,
    drop,
    removeAt,
    /** A slot write is in flight (a move, an insert or a removal). */
    slotBusy: computed(
      () => move.isPending.value || arrange.isPending.value || remove.isPending.value,
    ),
    editOpen,
    editError,
    editPending: update.isPending,
    openEdit,
    submitEdit,
    deleteOpen,
    deleteError,
    deletePending: destroy.isPending,
    confirmDelete,
  }
}
