// The "you own" overlay on someone else's public binder, pure. The binder's slots come from
// the public read (the same for every visitor, never a per-viewer field); the counts come
// from a separate authed read of the *viewer's own* collection (`/api/collection/{game}/owned`
// through `useOwnedCounts`). A slot is a physical copy of one printing, so the match is the
// **exact printing** (card id), never gameplay identity; etched is held as foil, so a
// printing has two finishes (`docs/invariants.md` § Binders).

import type { BinderSlot, Card, OwnedCountsMap } from '@/lib/api'
import { pageOf } from '@/lib/binderPages'

/** The viewer's copies of one printing, by finish. */
export interface PrintingOwnership {
  /** Every finish. */
  owned: number
  nonFoil: number
  foil: number
}

/** One slot's answer: the viewer's copies of the slot's printing (any finish), and whether any
 * is in the slot's own finish. */
export interface SlotOwnership extends PrintingOwnership {
  /** The slot's finish. */
  slotFoil: boolean
  /** The viewer holds at least one copy in the slot's finish. */
  inFinish: boolean
}

export interface BinderOwnershipSummary {
  /** Slots the viewer could fill from their collection: per printing, the lesser of the
   * binder's slots of it and the viewer's copies (three slots and one copy count 1). */
  matched: number
  /** Filled slots with a card (an orphaned `card: null` slot is not counted). */
  total: number
  /** 0-based pages holding at least one slot whose printing the viewer owns, ascending — the
   * front cover as `COVER_PAGE` (-1), so first. */
  pages: number[]
}

export interface BinderOwnership {
  /** Keyed by slot position; slots with no card are absent. */
  bySlot: Map<number, SlotOwnership>
  summary: BinderOwnershipSummary
}

/** The distinct printings behind the binder's slots, in first-seen order — one id each for the
 * batched lookup (it keys its cache on the id list). Slots with no card are skipped. */
export function binderCards(slots: readonly BinderSlot[]): Card[] {
  const seen = new Set<string>()
  const out: Card[] = []
  for (const { card } of slots) {
    if (!card || seen.has(card.id)) continue
    seen.add(card.id)
    out.push(card)
  }
  return out
}

/** The viewer's copies of one printing; zero when the map doesn't hold it. */
export function printingOwnership(counts: OwnedCountsMap, cardId: string): PrintingOwnership {
  const held = counts[cardId]
  const nonFoil = held?.quantity ?? 0
  const foil = held?.foil_quantity ?? 0
  return { owned: nonFoil + foil, nonFoil, foil }
}

/** The per-slot answers and the summary for a binder against the viewer's counts. */
export function binderOwnership(
  slots: readonly BinderSlot[],
  counts: OwnedCountsMap,
  rows: number,
  cols: number,
): BinderOwnership {
  const bySlot = new Map<number, SlotOwnership>()
  const slotsPerPrinting = new Map<string, number>()
  const pages = new Set<number>()
  let total = 0
  for (const slot of slots) {
    if (!slot.card) continue
    total++
    const id = slot.card.id
    slotsPerPrinting.set(id, (slotsPerPrinting.get(id) ?? 0) + 1)
    const held = printingOwnership(counts, id)
    bySlot.set(slot.position, {
      ...held,
      slotFoil: slot.foil,
      inFinish: (slot.foil ? held.foil : held.nonFoil) > 0,
    })
    if (held.owned > 0) pages.add(pageOf(slot.position, rows, cols))
  }
  let matched = 0
  for (const [id, inBinder] of slotsPerPrinting) {
    matched += Math.min(inBinder, printingOwnership(counts, id).owned)
  }
  return { bySlot, summary: { matched, total, pages: [...pages].sort((a, b) => a - b) } }
}

/** The chip's text: "You own 2", or with the other finish named when none is in the slot's
 * ("You own 1 · non-foil" on a foil slot). */
export function ownershipChipText(own: SlotOwnership): string {
  if (own.inFinish) return `You own ${own.owned}`
  return `You own ${own.owned} · ${own.slotFoil ? 'non-foil' : 'foil'}`
}

/** The finish split, for the chip's tooltip and screen readers: "1 non-foil, 2 foil". */
export function ownershipSplitText(own: PrintingOwnership): string {
  return `${own.nonFoil} non-foil, ${own.foil} foil`
}

/** The chip's tooltip: "Your collection holds 3 copies of this printing — 1 non-foil, 2 foil". */
export function ownershipTooltip(own: PrintingOwnership): string {
  const copies = own.owned === 1 ? 'copy' : 'copies'
  return `Your collection holds ${own.owned} ${copies} of this printing — ${ownershipSplitText(own)}`
}
