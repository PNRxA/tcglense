import { computed, ref, type Ref } from 'vue'
import { usePlaceBinderCardsMutation } from '@/composables/binderQueries'
import { ApiError, BINDER_NOT_IN_COLLECTION, type BinderDetail, type Card } from '@/lib/api'
import { nextFreeSlot, usedPositions } from '@/lib/binderPages'

// Putting one copy into a binder slot, and the linked binder's consent step. A linked
// binder's slots are copies of the collection; when the server can't cover a copy it answers
// `422 not_in_collection` (a stable code, never a message match), and the flow parks the
// request as `confirm` so the UI can ask "add it to your collection too?" — only an explicit
// yes resends it with `add_to_collection`. Nothing is ever added to the collection silently.
//
// Reserved slots (an import's gaps) are never "free": the next slot skips them, and a card
// placed without a slot the user chose goes to the gap reserved for that printing first — the
// server's rule for a position-less item, applied here because the SPA always sends one.

export interface PendingPlacement {
  card: Card
  foil: boolean
  position: number
  /** The position is the card's own gap, not the target. */
  gap?: boolean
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

  /** Whether the user picked the target slot (a pocket clicked), rather than it being the
   * next free one — only then does a card with a gap of its own not go to its gap. */
  const chosen = ref(false)

  const occupied = computed(() => new Set(binder.value ? usedPositions(binder.value) : []))

  /** Aim at `position`, or the first free slot when none is given. */
  function aim(position?: number | null) {
    chosen.value = position != null
    target.value = position ?? nextFreeSlot(occupied.value)
  }

  /** The gap reserved for this printing, when the user didn't pick a slot. */
  function gapFor(card: Card): number | null {
    if (chosen.value) return null
    return binder.value?.reserved.find((r) => r.card.id === card.id)?.position ?? null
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
      // Advance to the next free slot after the one just filled, for adding several in a row —
      // or, when the card went to its own gap, stay where the user was.
      const used = new Set(usedPositions(res.binder))
      const from = pending.gap ? (target.value ?? 0) : placed + 1
      target.value = nextFreeSlot(used, from)
      chosen.value = false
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
    const gap = gapFor(card)
    const position = gap ?? target.value ?? nextFreeSlot(occupied.value)
    if (position == null) {
      error.value = 'This binder is full.'
      return Promise.resolve('failed')
    }
    notice.value = ''
    return send(gap != null ? { card, foil, position, gap: true } : { card, foil, position }, false)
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
