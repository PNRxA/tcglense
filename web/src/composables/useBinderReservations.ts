import { computed, ref, type Ref } from 'vue'
import { useClearReservationMutation } from '@/composables/binderQueries'
import { useBinderPlacement } from '@/composables/useBinderPlacement'
import { ApiError, type BinderDetail } from '@/lib/api'
import { placeableFinishes } from '@/lib/binderPages'

// The owner's reserved pockets (an import's gaps): "Place this card" puts the printing the gap
// waits for into it through the normal placement flow — its own `useBinderPlacement`, so a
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
   * (an import's rule for its entries). */
  async function fill(position: number) {
    const gap = binder.value?.reserved.find((r) => r.position === position)
    if (!gap) return
    clearError.value = ''
    placement.aim(position)
    const finishes = placeableFinishes(gap.card)
    await placement.place(gap.card, !finishes.regular && finishes.foil)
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
