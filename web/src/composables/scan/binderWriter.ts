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
  scanWriteError,
  type ScanCommitOptions,
  type ScanLanded,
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
//   or nothing — and when the rollback can't reverse everything, what stayed comes back on the
//   error (`ScanCommitError.landed`, its own receipt) for the session to log, never dropped.
// * A refusal that names its reason (a full binder) is `refused` with the server's words; only
//   a transport/5xx failure is `failed` (see `scanWriteError`).
// * Undo removes exactly the slots it filled (checked against a fresh read first — a slot that
//   no longer holds that copy is left alone and reported), takes back the copies it added to
//   the collection (the additive adjust) for a finish whose slots all came out, and re-reserves
//   each slot that was a reserved gap before the write.

type BinderReceipt = Extract<ScanReceipt, { kind: 'binder' }>

function placedCounts(placed: BinderReceipt['placed']): ScanCounts {
  const foil = placed.filter((p) => p.foil).length
  return { quantity: placed.length - foil, foil_quantity: foil }
}

function copiesPhrase(total: number): string {
  return total === 1 ? 'One copy' : `${total} copies`
}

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

  /** What a reversal actually did — Undo's result, and the rollback's account of what stayed. */
  interface Reversal {
    problems: string[]
    /** Slots emptied. */
    removed: Set<number>
    /** Copies taken back out of the collection, per finish. */
    takenBack: ScanCounts
    removalFailed: boolean
  }

  async function reverse(receipt: BinderReceipt): Promise<Reversal> {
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
    let takenBack: ScanCounts = { quantity: 0, foil_quantity: 0 }
    const kept =
      receipt.addedToCollection.quantity -
      back.quantity +
      (receipt.addedToCollection.foil_quantity - back.foil_quantity)
    if (back.quantity > 0 || back.foil_quantity > 0) {
      try {
        await takeBack.mutateAsync({ game: receipt.game, id: receipt.cardId, counts: back })
        takenBack = back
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
    return { problems, removed, takenBack, removalFailed }
  }

  async function undo(receipt: BinderReceipt): Promise<ScanUndoResult> {
    const { problems, removed, removalFailed } = await reverse(receipt)
    // Settled unless a removal failed with nothing removed — then a retry may still work.
    return { done: removed.size > 0 || !removalFailed, problems }
  }

  /** Roll back the finish that landed before the other was refused. What the rollback couldn't
   * reverse is returned as its own receipt (with its counts), so the session logs it and Undo
   * can still reach it — never a plain failure that leaves copies behind with no log entry. */
  async function rollBack(
    receipt: BinderReceipt,
  ): Promise<{ landed?: ScanLanded; problems: string[] }> {
    let reversal: Reversal
    try {
      reversal = await reverse(receipt)
    } catch {
      // Couldn't even read the binder: everything that landed is still there.
      return {
        landed: { receipt, counts: placedCounts(receipt.placed) },
        problems: ["Couldn't take back the copies already placed."],
      }
    }
    const placed = receipt.placed.filter((p) => !reversal.removed.has(p.position))
    const addedToCollection: ScanCounts = {
      quantity: receipt.addedToCollection.quantity - reversal.takenBack.quantity,
      foil_quantity: receipt.addedToCollection.foil_quantity - reversal.takenBack.foil_quantity,
    }
    const stayed =
      placed.length > 0 || addedToCollection.quantity > 0 || addedToCollection.foil_quantity > 0
    if (!stayed) return { problems: reversal.problems }
    return {
      landed: {
        receipt: {
          ...receipt,
          placed,
          addedToCollection,
          gaps: receipt.gaps.filter((gap) => placed.some((p) => p.position === gap.position)),
        },
        counts: placedCounts(placed),
      },
      problems: reversal.problems,
    }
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
    // Any other refusal (a full binder, a gone binder) carries the server's reason.
    return scanWriteError(error, "Couldn't place the last card.")
  }

  const writer: ScanWriter = {
    mode: 'additive',
    async commit(card: Card, counts: ScanCounts, _previous, opts: ScanCommitOptions) {
      const gameSlug = game.value
      const id = binderId.value
      let before: BinderDetail
      try {
        // The gaps the placement may consume, as they stand right before it — read fresh, like
        // Undo's read, since Undo re-reserves exactly the slots this says were gaps.
        before = await fetchBinder(gameSlug, id)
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
          const refused = commitError(error, card)
          if (receipt.placed.length === 0) throw refused
          // The other finish already landed: take it back so the commit stays all or nothing —
          // and when that can't fully happen, say so and hand back what stayed.
          const { landed, problems } = await rollBack(receipt)
          if (!landed && problems.length === 0) throw refused
          const stayedCopies = landed ? landed.counts.quantity + landed.counts.foil_quantity : 0
          const stayed = landed
            ? stayedCopies > 0
              ? ` ${copiesPhrase(stayedCopies)} stayed in ${binderName.value} — undo it from the session list.`
              : ' Undo it from the session list.'
            : ''
          throw new ScanCommitError(
            refused.code,
            [refused.message + stayed, ...problems].join(' '),
            landed,
          )
        }
      }
      return receipt
    },
  }

  return { writer, undo, pending: place.isPending }
}
