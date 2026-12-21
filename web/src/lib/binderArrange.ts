// Rearranging a binder's pages, pure: what a pocket holds, which pockets a shift may land on,
// how many empty pockets "Close empty pockets" would close, range selection across pages, the
// landing-spot labels and the wording of every prompt, confirmation and notice. The SPA only
// ever sends intent — an `arrange` op and the positions the user picked — and the server lays
// the binder out (`docs/invariants.md` § Binders); everything here is affordance and wording,
// never a client-computed layout. Page slots only: a cover pocket (a negative position) is
// never part of the page order, so nothing here reads one.

import type { BinderDetail } from '@/lib/api'
import { BINDER_MAX_SLOTS, isCoverPosition, slotName } from '@/lib/binderPages'
import { plural } from '@/lib/plural'

/** What sits in the binder's page slots: copies and reserved gaps (cover pockets left out). */
export interface ArrangeOccupancy {
  cards: ReadonlySet<number>
  gaps: ReadonlySet<number>
}

export function arrangeOccupancy(
  binder: Pick<BinderDetail, 'slots' | 'reserved'>,
): ArrangeOccupancy {
  const cards = new Set<number>()
  const gaps = new Set<number>()
  for (const s of binder.slots) if (!isCoverPosition(s.position)) cards.add(s.position)
  for (const r of binder.reserved) if (!isCoverPosition(r.position)) gaps.add(r.position)
  return { cards, gaps }
}

function occupied(occ: ArrangeOccupancy, position: number): boolean {
  return occ.cards.has(position) || occ.gaps.has(position)
}

/** The last page slot holding a card or a gap at or after `from`, or -1 when none does. */
export function lastOccupied(occ: ArrangeOccupancy, from = 0): number {
  let last = -1
  for (const set of [occ.cards, occ.gaps]) {
    for (const p of set) if (p >= from && p > last) last = p
  }
  return last
}

/** Whether a shift of everything at `from` and after may start at `to` — the server's own
 * rule, for the landing spots only (it still decides): leftward, every slot in `[to, from)`
 * must be empty; rightward, the last card or gap must still fit in the binder. */
export function canShiftTo(occ: ArrangeOccupancy, from: number, to: number): boolean {
  if (to === from || to < 0 || from < 0 || to >= BINDER_MAX_SLOTS) return false
  if (to < from) {
    for (let p = to; p < from; p++) if (occupied(occ, p)) return false
    return true
  }
  const last = lastOccupied(occ, from)
  return last < 0 || last + (to - from) < BINDER_MAX_SLOTS
}

/** The furthest slot a shift of everything at `from` and after may start at (`canShiftTo`'s
 * rightward bound: the last card or gap lands on the binder's last slot), or `null` when nothing
 * sits at or after `from` (nothing to shift). */
export function furthestShiftLanding(occ: ArrangeOccupancy, from: number): number | null {
  const last = lastOccupied(occ, from)
  if (from < 0 || last < 0) return null
  return BINDER_MAX_SLOTS - 1 - (last - from)
}

/** Empty pockets at or after `from` before the last card or gap — what "Close empty pockets"
 * closes. */
export function emptyPocketCount(occ: ArrangeOccupancy, from = 0): number {
  const last = lastOccupied(occ, from)
  let empty = 0
  for (let p = Math.max(0, from); p < last; p++) if (!occupied(occ, p)) empty++
  return empty
}

/** Whether a block of `size` pockets may land with its first on `to`. */
export function canBlockLand(size: number, to: number): boolean {
  return size > 0 && to >= 0 && to + size <= BINDER_MAX_SLOTS
}

/** The furthest slot a block of `size` pockets may land its first on (`canBlockLand`), or
 * `null` for an empty block. */
export function furthestBlockLanding(size: number): number | null {
  return size > 0 ? BINDER_MAX_SLOTS - size : null
}

/** Every page slot from `a` to `b`, both included, ascending. */
export function slotRange(a: number, b: number): number[] {
  const lo = Math.max(0, Math.min(a, b))
  const hi = Math.min(BINDER_MAX_SLOTS - 1, Math.max(a, b))
  const out: number[] = []
  for (let p = lo; p <= hi; p++) out.push(p)
  return out
}

/** The selection after a click on `position`: a plain click toggles it; a Shift-click with an
 * anchor (the last pocket clicked) adds the whole run between them, whichever pages it spans.
 * Cover positions are never selectable. */
export function toggleSelection(
  selected: ReadonlySet<number>,
  position: number,
  anchor: number | null,
  range: boolean,
): Set<number> {
  const next = new Set(selected)
  if (isCoverPosition(position)) return next
  if (range && anchor != null) {
    for (const p of slotRange(anchor, position)) next.add(p)
  } else if (next.has(position)) {
    next.delete(position)
  } else {
    next.add(position)
  }
  return next
}

/** "Select page": the pockets on show join the selection — or, when every one already has,
 * leave it. */
export function togglePageSelection(
  selected: ReadonlySet<number>,
  page: readonly number[],
): Set<number> {
  const slots = page.filter((p) => !isCoverPosition(p))
  const next = new Set(selected)
  const all = slots.length > 0 && slots.every((p) => next.has(p))
  for (const p of slots) {
    if (all) next.delete(p)
    else next.add(p)
  }
  return next
}

export interface SelectionSummary {
  cards: number
  gaps: number
  empty: number
}

/** What a set of pockets holds. */
export function summarize(occ: ArrangeOccupancy, positions: Iterable<number>): SelectionSummary {
  const out = { cards: 0, gaps: 0, empty: 0 }
  for (const p of positions) {
    if (occ.cards.has(p)) out.cards++
    else if (occ.gaps.has(p)) out.gaps++
    else out.empty++
  }
  return out
}

/** The selection's positions, ascending (the order an op sends them in). */
export function sortedPositions(selected: Iterable<number>): number[] {
  return [...selected].sort((a, b) => a - b)
}

/** "2 cards, 1 gap and 3 empty pockets" — the parts that aren't zero; "nothing" when none is. */
export function describeSummary(s: SelectionSummary): string {
  const parts: string[] = []
  if (s.cards) parts.push(plural(s.cards, 'card'))
  if (s.gaps) parts.push(plural(s.gaps, 'gap'))
  if (s.empty) parts.push(plural(s.empty, 'empty pocket'))
  return joinParts(parts) || 'nothing'
}

function joinParts(parts: string[]): string {
  if (parts.length <= 1) return parts[0] ?? ''
  return `${parts.slice(0, -1).join(', ')} and ${parts[parts.length - 1]}`
}

// ----- Landing spots -----

/** A pocket offered as a landing spot: the overlay's word and its accessible name. */
export interface SlotLanding {
  label: string
  aria: string
}

/** How a single card picked up with "Move…" lands: `swap` (a filled pocket swaps), or
 * `insert` (the card is lifted out and the cards between shift along by one). */
export type BinderMoveMode = 'swap' | 'insert'

export function isBinderMoveMode(value: unknown): value is BinderMoveMode {
  return value === 'swap' || value === 'insert'
}

/** "Slot 4" / "Cover pocket 2". */
export function slotTitle(position: number): string {
  const name = slotName(position)
  return name.charAt(0).toUpperCase() + name.slice(1)
}

/** Whether a single-card move from `from` to `to` inserts: only in insert mode and only
 * between page slots — the cover isn't in the page order, so a move to or from it swaps. */
export function movesByInsert(mode: BinderMoveMode, from: number, to: number): boolean {
  return mode === 'insert' && !isCoverPosition(from) && !isCoverPosition(to)
}

/** The landing spot for a card picked up at `from`: "Insert here" when it inserts, else
 * "Swap" over a filled pocket and "Move here" over an empty one. None on its own pocket. */
export function moveLanding(
  from: number,
  to: number,
  filled: boolean,
  mode: BinderMoveMode,
): SlotLanding | null {
  if (from === to) return null
  const title = slotTitle(to)
  if (movesByInsert(mode, from, to)) return { label: 'Insert here', aria: `Insert here — ${title}` }
  return filled
    ? { label: 'Swap', aria: `Move here — ${title} (swap)` }
    : { label: 'Move here', aria: `Move here — ${title}` }
}

/** The landing spot for "Shift from here…" — only where the shift may go (`canShiftTo`). */
export function shiftLanding(occ: ArrangeOccupancy, from: number, to: number): SlotLanding | null {
  if (!canShiftTo(occ, from, to)) return null
  return { label: 'Shift here', aria: `Shift here — ${slotTitle(to)}` }
}

/** The landing spot for a selected block: every page pocket it fits from. */
export function blockLanding(size: number, to: number): SlotLanding | null {
  if (!canBlockLand(size, to)) return null
  return { label: 'Insert here', aria: `Move the selection here — ${slotTitle(to)}` }
}

// ----- Wording -----

/** The move banner's one-line explanation of the current mode. */
export function movePrompt(mode: BinderMoveMode): string {
  return mode === 'insert'
    ? 'Pick where the card goes — the cards between shift along by one.'
    : 'Pick a pocket to move the card to — a filled one swaps.'
}

export const SHIFT_PROMPT =
  'Pick the pocket this one should land on — it and everything after it move together.'

/** The question before a removal, or null when none is needed (at most one card goes). */
export function removeConfirmTitle(s: SelectionSummary): string | null {
  if (s.cards <= 1) return null
  const gaps = s.gaps ? ` and clear ${plural(s.gaps, 'gap')}` : ''
  return `Remove ${plural(s.cards, 'card')}${gaps}?`
}

/** The removal dialog's detail line. */
export function removeConfirmDetail(closeUp: boolean, pockets: number, linked: boolean): string {
  const layout = closeUp
    ? `The ${plural(pockets, 'pocket')} close up — everything after them moves back.`
    : 'The pockets stay, empty.'
  return linked ? `${layout} Your collection keeps every card.` : layout
}

export function compactConfirmTitle(empty: number): string {
  return `Close ${plural(empty, 'empty pocket')}?`
}

export const COMPACT_CONFIRM_DETAIL =
  'Every card and gap after them moves back. Reserved gaps stay.'

/** The counts an arrange answers. */
export interface ArrangeCounts {
  moved: number
  removed: number
  cleared: number
}

export type ArrangeNoticeKind = 'move' | 'shift' | 'remove' | 'compact'

/** The success line for an arrange. `closedUp` is the pockets a close-up removal deleted;
 * `closed` the empty pockets "Close empty pockets" closed (both the request's own count). */
export function arrangeNotice(
  kind: ArrangeNoticeKind,
  res: ArrangeCounts,
  extra: { closedUp?: number; closed?: number } = {},
): string {
  if (kind === 'remove') {
    const parts: string[] = []
    if (res.removed) parts.push(`removed ${plural(res.removed, 'card')}`)
    if (res.cleared) parts.push(`cleared ${plural(res.cleared, 'gap')}`)
    // A close-up that changed anything (a card or gap moved back counts) deleted its pockets.
    const changed = res.moved + res.removed + res.cleared > 0
    if (extra.closedUp && changed) parts.push(`closed up ${plural(extra.closedUp, 'pocket')}`)
    const text = parts.join(', ')
    return text ? `${text.charAt(0).toUpperCase()}${text.slice(1)}.` : 'Nothing to remove.'
  }
  if (res.moved === 0) return 'Nothing moved — it was already there.'
  const moved = plural(res.moved, 'card or gap', 'cards and gaps')
  if (kind === 'compact') {
    return extra.closed
      ? `Closed ${plural(extra.closed, 'empty pocket')} — ${moved} moved back.`
      : `Moved ${moved} back.`
  }
  if (kind === 'shift') return `Shifted ${moved}.`
  return `Moved ${moved}.`
}
