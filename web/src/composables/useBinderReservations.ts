import { computed, ref, watch, type Ref } from 'vue'
import {
  useClearReservationMutation,
  useFillReservationsMutation,
} from '@/composables/binderQueries'
import { useBinderPlacement } from '@/composables/useBinderPlacement'
import { ApiError, type BinderDetail } from '@/lib/api'
import { placeableFinishes } from '@/lib/binderPages'

// The owner's reserved pockets (gaps, an import's or reserved by hand): "Place this card" puts
// a copy into the gap through the normal placement flow — the copy the server's dry run named
// for it (`reserved[].fill_copy`, possibly a held foil-★ for its base) when there is one, else
// the printing the gap waits for — through its own `useBinderPlacement`, so a linked binder
// that can't cover the copy stops at the same explicit collection yes (`placement.confirm`) —
// and "Clear gap" / "Clear all gaps" end reservations without touching any card. Moving a card
// onto a gap is the editor's ordinary move (the server ends the gap).
// "Fill N gaps" (linked binders) fills every gap the collection has a free copy for in one
// request — the count is the server's own dry run (`summary.fillable_count`), never a client
// copy of the cover, and it never adds to the collection, so it needs no collection yes.

export function useBinderReservations(game: Ref<string>, binder: Ref<BinderDetail | undefined>) {
  const placement = useBinderPlacement(game, binder)
  const clearing = useClearReservationMutation()
  const filling = useFillReservationsMutation()

  const clearError = ref('')
  /** The "Clear all gaps" confirmation. */
  const clearAllOpen = ref(false)
  /** The "Fill N gaps" confirmation. */
  const fillAllOpen = ref(false)

  /** Gaps a fill from the collection would place right now (the server's dry run; 0 for a
   * standalone binder or a public read). */
  const fillable = computed(() => binder.value?.summary.fillable_count ?? 0)

  // A placement starting (a gap's "Place this card", or the collection yes after it) is a new
  // gap action: an earlier clear/fill error no longer applies.
  watch(placement.pending, (pending) => {
    if (pending) clearError.value = ''
  })

  /** Place a copy into the gap. When the server's dry run named one (`fill_copy` — a free copy
   * of the gap's printing or, through its grid row, a held foil-★ for its base), exactly that
   * printing and finish, no other finish tried: the collection covers it (if it changed
   * meanwhile, the usual collection yes follows). Otherwise the gap's own card — in the regular
   * finish unless the printing is foil-only (an import's rule for its entries); in a linked
   * binder whose collection can't cover that finish, the other finish (when the printing has
   * it) is tried once before asking; the yes, if still needed, is for the finish first
   * intended. */
  async function fill(position: number) {
    const current = binder.value
    const gap = current?.reserved.find((r) => r.position === position)
    if (!current || !gap) return
    clearError.value = ''
    placement.aim(position)
    const copy = gap.fill_copy
    if (copy) {
      await placement.place(gap.card, copy.foil, { cardId: copy.card_id })
      return
    }
    const finishes = placeableFinishes(gap.card)
    const foil = !finishes.regular && finishes.foil
    const other = foil ? finishes.regular : finishes.foil
    await placement.place(gap.card, foil, { orOtherFinish: current.linked && other })
  }

  /** Fill every gap the collection has a free copy for — one request, nothing added to the
   * collection. */
  async function fillAll() {
    const current = binder.value
    if (!current) return
    clearError.value = ''
    placement.error.value = ''
    placement.notice.value = ''
    try {
      const res = await filling.mutateAsync({ game: game.value, binderId: current.id })
      fillAllOpen.value = false
      const left = res.remaining > 0 ? ` — ${res.remaining} still reserved` : ''
      placement.notice.value =
        res.filled > 0
          ? `Filled ${res.filled} gap${res.filled === 1 ? '' : 's'} from your collection${left}.`
          : 'No gap could be filled — your collection has no free copy for any of them.'
    } catch (e) {
      fillAllOpen.value = false
      clearError.value = e instanceof ApiError ? e.message : 'Could not fill the gaps.'
    }
  }

  /** Clear one gap, or every gap when `position` is omitted. */
  async function clear(position?: number) {
    const current = binder.value
    if (!current) return
    clearError.value = ''
    placement.error.value = ''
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
    fillable,
    fillAll,
    fillAllOpen,
    error: computed(() => clearError.value || placement.error.value),
    notice: placement.notice,
    busy: computed(
      () => clearing.isPending.value || filling.isPending.value || placement.pending.value,
    ),
  }
}
