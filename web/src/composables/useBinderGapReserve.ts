import { computed, ref, type Ref } from 'vue'
import { useReserveBinderSlotsMutation } from '@/composables/binderQueries'
import { ApiError, type BinderDetail, type Card } from '@/lib/api'
import {
  isCoverPosition,
  nextFreeCoverPocket,
  nextFreeSlot,
  slotName,
  usedPositions,
} from '@/lib/binderPages'

// Leaving a gap by hand: the picker's "Leave a gap" mode. A gap (a `binder_reservations` row —
// the same one an import leaves) holds a pocket for a card the owner doesn't have yet; it is
// never a copy, so there is no finish and no collection step, linked binder or not. Every
// reserve sends the target slot explicitly (the user aimed it — a clicked pocket, a gap being
// re-reserved, or the next free slot), then steps to the next free slot after it so several can
// be reserved in a row — after a cover pocket, the cover's next free pocket, then the lowest
// free page slot. A cover pocket is only ever reserved when aimed at (a clicked pocket): "Leave
// gaps" with no pocket aims at the first free page slot. Re-reserving a gap is the server's rule
// (the slot now waits for the new card); a filled slot is its 409.

/** The binder card picker's two modes: put a copy in a pocket, or leave a gap there. */
export type BinderPickerMode = 'add' | 'gap'

export function useBinderGapReserve(game: Ref<string>, binder: Ref<BinderDetail | undefined>) {
  const mutation = useReserveBinderSlotsMutation()

  /** The slot the next gap goes into. */
  const target = ref<number | null>(null)
  const error = ref('')
  /** The last success, worded for a live region ("Reserved slot 4 for Sol Ring."). */
  const notice = ref('')

  /** Aim at `position` (an empty pocket — a cover pocket included — or a gap to re-reserve), or
   * the first free page slot. */
  function aim(position?: number | null) {
    const used = new Set(binder.value ? usedPositions(binder.value) : [])
    target.value = position ?? nextFreeSlot(used)
  }

  /** Reserve the target slot for `card`; `true` when it was reserved. */
  async function reserve(card: Card): Promise<boolean> {
    const current = binder.value
    if (!current) return false
    const position = target.value
    if (position == null) {
      error.value = 'This binder is full.'
      return false
    }
    error.value = ''
    notice.value = ''
    try {
      const res = await mutation.mutateAsync({
        game: game.value,
        binderId: current.id,
        items: [{ card_id: card.id, position }],
      })
      const reserved = res.positions[0] ?? position
      notice.value = `Reserved ${slotName(reserved)} for ${card.name}.`
      const used = new Set(usedPositions(res.binder))
      target.value = isCoverPosition(reserved)
        ? (nextFreeCoverPocket(used, res.binder.cover_slots, reserved) ?? nextFreeSlot(used))
        : nextFreeSlot(used, reserved + 1)
      return true
    } catch (e) {
      error.value = e instanceof ApiError ? e.message : 'Could not reserve the slot. Please retry.'
      return false
    }
  }

  return {
    target,
    aim,
    error,
    notice,
    pending: computed(() => mutation.isPending.value),
    reserve,
  }
}
