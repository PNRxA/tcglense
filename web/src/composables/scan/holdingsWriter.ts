import type { Ref } from 'vue'
import type { Card } from '@/lib/api'
import { useSetCollectionEntryMutation } from '@/composables/useCollection'
import { useSetWishlistEntryMutation } from '@/composables/useWishlist'
import {
  ScanCommitError,
  type ScanCounts,
  type ScanReceipt,
  type ScanUndoResult,
  type ScanWriter,
} from '@/composables/scan/types'

// The twin surfaces' scan writer, parametrized by surface — the collection and the wish list
// write through their own shared-seam set-entry mutation (`makeHoldingQueries`), never a copy of
// the other's path. Writes are ABSOLUTE (the panel edits the holding's total), so Undo restores
// the counts from before the write; the session rebases an open match on the same printing.

export type HoldingSurface = 'collection' | 'wishlist'

export function useHoldingsScanWriter(surface: HoldingSurface, game: Ref<string>) {
  const mutation =
    surface === 'collection' ? useSetCollectionEntryMutation() : useSetWishlistEntryMutation()

  async function write(cardId: string, counts: ScanCounts, gameSlug = game.value) {
    await mutation.mutateAsync({
      game: gameSlug,
      id: cardId,
      quantity: counts.quantity,
      foil_quantity: counts.foil_quantity,
    })
  }

  const writer: ScanWriter = {
    mode: 'absolute',
    async commit(card: Card, counts: ScanCounts, previous: ScanCounts): Promise<ScanReceipt> {
      try {
        await write(card.id, counts)
      } catch {
        throw new ScanCommitError('failed', "Couldn't save the last card.")
      }
      return {
        kind: 'holdings',
        surface,
        game: game.value,
        cardId: card.id,
        previous: { ...previous },
        next: { ...counts },
      }
    },
  }

  /** Put the holding back to its counts from before the write (both zero deletes the row).
   * Rejects when the write fails — nothing was undone then. */
  async function undo(
    receipt: Extract<ScanReceipt, { kind: 'holdings' }>,
  ): Promise<ScanUndoResult> {
    await write(receipt.cardId, receipt.previous, receipt.game)
    return { done: true, problems: [] }
  }

  return { writer, undo, pending: mutation.isPending }
}
