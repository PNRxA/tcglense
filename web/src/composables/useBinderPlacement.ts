import { computed, ref, type Ref } from 'vue'
import { usePlaceBinderCardsMutation } from '@/composables/binderQueries'
import { ApiError, BINDER_NOT_IN_COLLECTION, type BinderDetail, type Card } from '@/lib/api'
import { nextFreeSlot } from '@/lib/binderPages'

// Putting one copy into a binder slot, and the linked binder's consent step. A linked
// binder's slots are copies of the collection; when the server can't cover a copy it answers
// `422 not_in_collection` (a stable code, never a message match), and the flow parks the
// request as `confirm` so the UI can ask "add it to your collection too?" — only an explicit
// yes resends it with `add_to_collection`. Nothing is ever added to the collection silently.

export interface PendingPlacement {
  card: Card
  foil: boolean
  position: number
}

export type PlaceOutcome = 'placed' | 'needs-confirm' | 'failed'

export function useBinderPlacement(game: Ref<string>, binder: Ref<BinderDetail | undefined>) {
  const mutation = usePlaceBinderCardsMutation()

  /** The slot the next card goes into. */
  const target = ref<number | null>(null)
  /** A placement waiting on the user's "also add it to my collection" answer. */
  const confirm = ref<PendingPlacement | null>(null)
  const error = ref('')
  /** The last success, worded for a live region ("Added Sol Ring to slot 4."). */
  const notice = ref('')

  const occupied = computed(() => new Set(binder.value?.slots.map((s) => s.position) ?? []))

  /** Aim at `position`, or the first free slot when none is given. */
  function aim(position?: number | null) {
    target.value = position ?? nextFreeSlot(occupied.value)
  }

  async function send(pending: PendingPlacement, addToCollection: boolean): Promise<PlaceOutcome> {
    const current = binder.value
    if (!current) return 'failed'
    error.value = ''
    try {
      const res = await mutation.mutateAsync({
        game: game.value,
        binderId: current.id,
        items: [{ card_id: pending.card.id, foil: pending.foil, position: pending.position }],
        addToCollection,
      })
      confirm.value = null
      const placed = res.positions[0] ?? pending.position
      const finish = pending.foil ? 'foil ' : ''
      notice.value =
        res.added_to_collection > 0
          ? `Added ${finish}${pending.card.name} to slot ${placed + 1} — and to your collection.`
          : `Added ${finish}${pending.card.name} to slot ${placed + 1}.`
      // Advance to the next free slot after the one just filled, for adding several in a row.
      const filled = new Set(res.binder.slots.map((s) => s.position))
      target.value = nextFreeSlot(filled, placed + 1)
      return 'placed'
    } catch (e) {
      if (
        e instanceof ApiError &&
        e.code === BINDER_NOT_IN_COLLECTION &&
        current.linked &&
        !addToCollection
      ) {
        confirm.value = pending
        return 'needs-confirm'
      }
      error.value = e instanceof ApiError ? e.message : 'Could not add the card. Please retry.'
      return 'failed'
    }
  }

  /** Put `card` (in `foil` or regular) into the target slot. */
  function place(card: Card, foil: boolean): Promise<PlaceOutcome> {
    const position = target.value ?? nextFreeSlot(occupied.value)
    if (position == null) {
      error.value = 'This binder is full.'
      return Promise.resolve('failed')
    }
    notice.value = ''
    return send({ card, foil, position }, false)
  }

  /** The user agreed: place it and add the uncovered copy to the collection. */
  function confirmAdd(): Promise<PlaceOutcome> {
    const pending = confirm.value
    if (!pending) return Promise.resolve('failed')
    return send(pending, true)
  }

  function cancelConfirm() {
    confirm.value = null
  }

  return {
    target,
    aim,
    confirm,
    error,
    notice,
    pending: computed(() => mutation.isPending.value),
    place,
    confirmAdd,
    cancelConfirm,
  }
}
