import type { Ref } from 'vue'
import {
  ApiError,
  BINDER_NOT_IN_COLLECTION,
  type BinderDetail,
  type Card,
  type PlaceBinderCardItem,
} from '@/lib/api'
import { BINDER_NO_RESERVED_GAP } from '@/lib/api/binderScan'
import { slotName } from '@/lib/binderPages'
import {
  useReserveBinderSlotsMutation,
  useRemoveBinderCardMutation,
} from '@/composables/binderQueries'
import {
  useFetchBinder,
  useScanPlaceMutation,
  useTakeBackCollectionCopiesMutation,
} from '@/composables/scan/binderScanQueries'
import {
  ScanCommitError,
  type ScanCommitOptions,
  type ScanCounts,
  type ScanReceipt,
  type ScanUndoResult,
  type ScanWriter,
} from '@/composables/scan/types'

// The binder scan writer: each scanned copy is a physical copy placed in the binder, sent
// **position-less** — the server's own rule picks the slot (the card's reserved gap first, else
// the lowest free slot), never a client copy of it — and the slots are read off the answer.
//
// * A linked binder the collection can't cover answers `not_in_collection`; it becomes a
//   `ScanCommitError` the session turns into an explicit question. `add_to_collection` is sent
//   only with the user's yes (`opts.addToCollection` — the per-card consent or the session's
//   "also add to my collection" switch), and never to a standalone binder.
// * Gaps-only mode sends `reserved_only`; a card with no gap waiting is `no_reserved_gap`.
// * Each finish is its own request, so the answer's `added_to_collection` is attributable to a
//   finish for Undo; when the second fails, the first is rolled back, so a commit is still all
//   or nothing.
// * Undo removes exactly the slots it filled (checked against a fresh read first — a slot that
//   no longer holds that copy is left alone and reported), takes back the copies it added to
//   the collection (the additive adjust) for a finish whose slots all came out, and re-reserves
//   each slot that was a reserved gap before the write.

type BinderReceipt = Extract<ScanReceipt, { kind: 'binder' }>

export function useBinderScanWriter(
  game: Ref<string>,
  binderId: Ref<number>,
  gapsOnly: Ref<boolean>,
  binderName: Ref<string>,
) {
  const place = useScanPlaceMutation()
  const remove = useRemoveBinderCardMutation()
  const reserve = useReserveBinderSlotsMutation()
  const takeBack = useTakeBackCollectionCopiesMutation()
  const fetchBinder = useFetchBinder()

  async function undo(receipt: BinderReceipt): Promise<ScanUndoResult> {
    const problems: string[] = []
    // Fresh: the slots as they stand now (another tab, the binder page, an arrange).
    const binder = await fetchBinder(receipt.game, receipt.binderId)
    const removed = new Set<number>()
    let removalFailed = false
    for (const placed of receipt.placed) {
      const slot = binder.slots.find((s) => s.position === placed.position)
      if (!slot || slot.card?.id !== receipt.cardId || slot.foil !== placed.foil) {
        problems.push(`The copy in ${slotName(placed.position)} had moved, so it was left.`)
        continue
      }
      try {
        await remove.mutateAsync({
          game: receipt.game,
          binderId: receipt.binderId,
          position: placed.position,
        })
        removed.add(placed.position)
      } catch {
        removalFailed = true
        problems.push(`Couldn't empty ${slotName(placed.position)}.`)
      }
    }
    // Copies the placement added to the collection come back out only for a finish whose
    // copies all left the binder — otherwise the copy still in a slot would read "missing".
    const allOut = (foil: boolean) =>
      receipt.placed.every((p) => p.foil !== foil || removed.has(p.position))
    const back: ScanCounts = {
      quantity: allOut(false) ? receipt.addedToCollection.quantity : 0,
      foil_quantity: allOut(true) ? receipt.addedToCollection.foil_quantity : 0,
    }
    const kept =
      receipt.addedToCollection.quantity -
      back.quantity +
      (receipt.addedToCollection.foil_quantity - back.foil_quantity)
    if (back.quantity > 0 || back.foil_quantity > 0) {
      try {
        await takeBack.mutateAsync({ game: receipt.game, id: receipt.cardId, counts: back })
      } catch {
        problems.push("Couldn't take the added copies back out of your collection.")
      }
    }
    if (kept > 0) {
      problems.push('The copies added to your collection were kept, since one is still placed.')
    }
    const regaps = receipt.gaps.filter((gap) => removed.has(gap.position))
    if (regaps.length > 0) {
      try {
        await reserve.mutateAsync({
          game: receipt.game,
          binderId: receipt.binderId,
          items: regaps.map((gap) => ({ card_id: gap.cardId, position: gap.position })),
        })
      } catch {
        problems.push("Couldn't reserve the emptied gap again.")
      }
    }
    // Settled unless a removal failed with nothing removed — then a retry may still work.
    return { done: removed.size > 0 || !removalFailed, problems }
  }

  function commitError(error: unknown, card: Card): ScanCommitError {
    if (error instanceof ApiError && error.code === BINDER_NOT_IN_COLLECTION) {
      return new ScanCommitError(
        'not_in_collection',
        `Your collection doesn't cover ${card.name} for ${binderName.value}.`,
      )
    }
    if (error instanceof ApiError && error.code === BINDER_NO_RESERVED_GAP) {
      return new ScanCommitError(
        'no_reserved_gap',
        `No gap is reserved for ${card.name} in ${binderName.value}.`,
      )
    }
    if (error instanceof ApiError && error.status === 422) {
      return new ScanCommitError('failed', error.message)
    }
    return new ScanCommitError('failed', "Couldn't place the last card.")
  }

  const writer: ScanWriter = {
    mode: 'additive',
    async commit(card: Card, counts: ScanCounts, _previous, opts: ScanCommitOptions) {
      const gameSlug = game.value
      const id = binderId.value
      let before: BinderDetail
      try {
        // The gaps the placement may consume, as they stood before it (the copy its own last
        // write seeded is current enough).
        before = await fetchBinder(gameSlug, id, 5_000)
      } catch (error) {
        throw commitError(error, card)
      }
      const reservedBefore = new Map(before.reserved.map((gap) => [gap.position, gap.card.id]))
      const receipt: BinderReceipt = {
        kind: 'binder',
        game: gameSlug,
        binderId: id,
        cardId: card.id,
        placed: [],
        addedToCollection: { quantity: 0, foil_quantity: 0 },
        gaps: [],
      }
      const finishes: Array<[boolean, number]> = [
        [false, counts.quantity],
        [true, counts.foil_quantity],
      ]
      for (const [foil, count] of finishes) {
        if (count <= 0) continue
        const items: PlaceBinderCardItem[] = Array.from({ length: count }, () => ({
          card_id: card.id,
          foil,
        }))
        try {
          const res = await place.mutateAsync({
            game: gameSlug,
            binderId: id,
            body: {
              items,
              ...(opts.addToCollection && before.linked ? { add_to_collection: true } : {}),
              ...(gapsOnly.value ? { reserved_only: true } : {}),
            },
          })
          for (const position of res.positions) {
            receipt.placed.push({ position, foil })
            const gapCard = reservedBefore.get(position)
            if (gapCard) receipt.gaps.push({ position, cardId: gapCard })
          }
          if (foil) receipt.addedToCollection.foil_quantity += res.added_to_collection
          else receipt.addedToCollection.quantity += res.added_to_collection
        } catch (error) {
          // The other finish already landed: take it back so the commit stays all or nothing.
          if (receipt.placed.length > 0) await undo(receipt).catch(() => undefined)
          throw commitError(error, card)
        }
      }
      return receipt
    },
  }

  return { writer, undo, pending: place.isPending }
}
