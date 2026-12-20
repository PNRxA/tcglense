import { computed, ref, type Ref } from 'vue'
import { useClearReservationMutation } from '@/composables/binderQueries'
import { useBinderPlacement } from '@/composables/useBinderPlacement'
import { ApiError, type BinderDetail } from '@/lib/api'
import { placeableFinishes } from '@/lib/binderPages'

// The owner's reserved pockets (gaps, an import's or reserved by hand): "Place this card" puts
// the printing the gap waits for into it through the normal placement flow — its own `useBinderPlacement`, so a
// linked binder that can't cover the copy stops at the same explicit collection yes
// (`placement.confirm`) — and "Clear gap" / "Clear all gaps" end reservations without touching
// any card. Moving a card onto a gap is the editor's ordinary move (the server ends the gap).

export function useBinderReservations(game: Ref<string>, binder: Ref<BinderDetail | undefined>) {
  const placement = useBinderPlacement(game, binder)
  const clearing = useClearReservationMutation()

  const clearError = ref('')
  /** The "Clear all gaps" confirmation. */
  const clearAllOpen = ref(false)

  /** Place the gap's own card into it — in the regular finish unless the printing is foil-only
   * (an import's rule for its entries). In a linked binder whose collection can't cover that
   * finish, the other finish (when the printing has it) is tried once before asking — a free
   * foil copy fills the gap without touching the collection; the yes, if still needed, is for
   * the finish first intended. */
  async function fill(position: number) {
    const current = binder.value
    const gap = current?.reserved.find((r) => r.position === position)
    if (!current || !gap) return
    clearError.value = ''
    placement.aim(position)
    const finishes = placeableFinishes(gap.card)
    const foil = !finishes.regular && finishes.foil
    const other = foil ? finishes.regular : finishes.foil
    await placement.place(gap.card, foil, { orOtherFinish: current.linked && other })
  }

  /** Clear one gap, or every gap when `position` is omitted. */
  async function clear(position?: number) {
    const current = binder.value
    if (!current) return
    clearError.value = ''
    placement.notice.value = ''
    try {
      await clearing.mutateAsync({ game: game.value, binderId: current.id, position })
      clearAllOpen.value = false
    } catch (e) {
      clearError.value = e instanceof ApiError ? e.message : 'Could not clear the gap.'
    }
  }

  return {
    placement,
    fill,
    clear,
    clearAllOpen,
    error: computed(() => clearError.value || placement.error.value),
    notice: placement.notice,
    busy: computed(() => clearing.isPending.value || placement.pending.value),
  }
}
