import { computed, ref, type Ref } from 'vue'
import { usePlaceBinderCardsMutation } from '@/composables/binderQueries'
import {
  ApiError,
  BINDER_NOT_IN_COLLECTION,
  type BinderDetail,
  type Card,
  type PlaceBinderCardItem,
} from '@/lib/api'
import {
  isCoverPosition,
  nextFreeCoverPocket,
  nextFreeSlot,
  slotName,
  usedPositions,
} from '@/lib/binderPages'

// Putting one copy into a binder slot, and the linked binder's consent step. A linked
// binder's slots are copies of the collection; when the server can't cover a copy it answers
// `422 not_in_collection` (a stable code, never a message match), and the flow parks the
// request as `confirm` so the UI can ask "add it to your collection too?" — only an explicit
// yes resends it with `add_to_collection`. Nothing is ever added to the collection silently.
//
// Reserved slots (gaps — an import's or reserved by hand) are never "free": the next slot skips them. When the user
// didn't pick the pocket — the target is just the lowest free slot — the item goes out with no
// `position`, so the server applies its own rule (the slot reserved for the printing's grid
// identity — a held foil-★ fills its base's gap — else the lowest slot neither filled nor
// reserved, i.e. the target) and the slot is read back off the answer. A pocket the user
// clicked — or a run continuing past the lowest free slot — is sent as that position and wins.
// The front cover (negative positions) is only ever a clicked pocket: after placing there the
// run steps to the cover's next free pocket (a reserved one is taken, like a page gap), and
// once the cover is full falls back to the position-less rule above — a card never lands on
// the cover unasked, bar the server's own rule filling a cover pocket reserved for its printing
// (that reservation is the asking).

export interface PendingPlacement {
  /** The card placed — it names the placement in the notice and the consent. */
  card: Card
  /** The printing actually sent, when it isn't `card` itself: a gap's `fill_copy` (a held
   * foil-★ for its base — the same printed card, so `card` still names it). */
  cardId?: string
  foil: boolean
  /** The slot asked for; null = the server's choice (the printing's gap, else the lowest free). */
  position: number | null
}

export type PlaceOutcome = 'placed' | 'needs-confirm' | 'failed'

export interface PlaceOptions {
  /** On a `not_in_collection` refusal, try once more in the other finish before asking (a free
   * copy in that finish may cover it); a consent, if still needed, is for `foil` as asked. */
  orOtherFinish?: boolean
  /** Send this printing instead of `card.id` (see `PendingPlacement.cardId`). */
  cardId?: string
}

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

  type Attempt = 'placed' | 'uncovered' | 'failed'

  async function attempt(
    current: BinderDetail,
    pending: PendingPlacement,
    addToCollection: boolean,
  ): Promise<Attempt> {
    error.value = ''
    const item: PlaceBinderCardItem = {
      card_id: pending.cardId ?? pending.card.id,
      foil: pending.foil,
    }
    if (pending.position != null) item.position = pending.position
    try {
      const res = await mutation.mutateAsync({
        game: game.value,
        binderId: current.id,
        items: [item],
        addToCollection,
      })
      confirm.value = null
      const placed = res.positions[0] ?? pending.position ?? target.value ?? 0
      const finish = pending.foil ? 'foil ' : ''
      notice.value =
        res.added_to_collection > 0
          ? `Added ${finish}${pending.card.name} to ${slotName(placed)} — and to your collection.`
          : `Added ${finish}${pending.card.name} to ${slotName(placed)}.`
      // Advance to the next free slot after the one just filled, for adding several in a row —
      // or, when the card went to its own gap (not the target — a reserved cover pocket
      // included), stay where the user was. After an aimed cover pocket: the cover's next free
      // pocket (a reserved one is taken), else the lowest free page slot.
      const used = new Set(usedPositions(res.binder))
      if (isCoverPosition(placed) && placed === target.value) {
        target.value =
          nextFreeCoverPocket(used, res.binder.cover_slots, placed) ?? nextFreeSlot(used)
      } else {
        const from = placed === target.value ? placed + 1 : (target.value ?? 0)
        target.value = nextFreeSlot(used, from)
      }
      chosen.value = false
      return 'placed'
    } catch (e) {
      if (
        e instanceof ApiError &&
        e.code === BINDER_NOT_IN_COLLECTION &&
        current.linked &&
        !addToCollection
      ) {
        return 'uncovered'
      }
      error.value = e instanceof ApiError ? e.message : 'Could not add the card. Please retry.'
      return 'failed'
    }
  }

  async function send(
    pending: PendingPlacement,
    addToCollection: boolean,
    alternate?: PendingPlacement,
  ): Promise<PlaceOutcome> {
    const current = binder.value
    if (!current) return 'failed'
    let outcome = await attempt(current, pending, addToCollection)
    if (outcome === 'uncovered' && alternate) {
      outcome = await attempt(current, alternate, false)
    }
    if (outcome === 'uncovered') {
      // Parked exactly as asked (position-less stays position-less); only a yes resends it.
      confirm.value = pending
      return 'needs-confirm'
    }
    return outcome
  }

  /** Put `card` (in `foil` or regular) into the target slot — or, unless the user picked the
   * pocket, wherever the server's own rule puts it (its gap first). */
  function place(card: Card, foil: boolean, opts: PlaceOptions = {}): Promise<PlaceOutcome> {
    const lowest = nextFreeSlot(occupied.value)
    // Not aimed yet, or aimed at the lowest free slot (null = none, a gap may still take it).
    const auto = !chosen.value && (target.value == null || target.value === lowest)
    const position = auto ? null : target.value
    if (!auto && position == null) {
      error.value = 'This binder is full.'
      return Promise.resolve('failed')
    }
    notice.value = ''
    const pending: PendingPlacement = { card, foil, position }
    if (opts.cardId != null) pending.cardId = opts.cardId
    const alternate = opts.orOtherFinish ? { ...pending, foil: !foil } : undefined
    return send(pending, false, alternate)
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
