// A binder's page maths, pure. The server stores only a linear 0-based slot `position`; a
// page is `floor(position / (rows * cols))`, derived here, so re-shaping a binder reflows its
// pages without moving a card (`docs/invariants.md` § Binders).

import type { BinderDetail, Card } from '@/lib/api'

/** Slots per binder (`MAX_BINDER_SLOTS`): positions are `0..BINDER_MAX_SLOTS`. */
export const BINDER_MAX_SLOTS = 1080
/** Rows/cols bounds, both dimensions. */
export const BINDER_MIN_DIM = 1
export const BINDER_MAX_DIM = 6
export const BINDER_DEFAULT_DIM = 3
export const BINDER_MAX_NAME = 200
export const BINDER_MAX_DESCRIPTION = 2000

/** Slots on one page. */
export function pageSize(rows: number, cols: number): number {
  return Math.max(1, rows) * Math.max(1, cols)
}

/** The 0-based page a slot sits on. */
export function pageOf(position: number, rows: number, cols: number): number {
  return Math.floor(position / pageSize(rows, cols))
}

/** How many pages the binder could ever have at this shape (the slot cap, rounded up). */
export function maxPages(rows: number, cols: number): number {
  return Math.ceil(BINDER_MAX_SLOTS / pageSize(rows, cols))
}

/** Every slot in use — filled or reserved (a gap). The page count and the last page read
 * these, so a trailing run of gaps is reachable; and a slot picked for a new card skips
 * them (a gap waits for its own printing). A public read carries no reservations. */
export function usedPositions(binder: Pick<BinderDetail, 'slots' | 'reserved'>): number[] {
  return [...binder.slots.map((s) => s.position), ...binder.reserved.map((r) => r.position)]
}

/** The binder's filled-slot cards in slot order, each printing once (its first slot) — the list
 * the card modal steps prev/next through (`useCardNavList`). Once, because the nav registry
 * finds a card by its first index: a repeated id would bounce the stepping back to an earlier
 * slot and never get past it. Gaps (reserved slots) and cards gone from the catalog are not
 * copies to look at, so they are left out. */
export function binderCardIds(slots: Pick<BinderDetail, 'slots'>['slots']): string[] {
  const ids = new Set<string>()
  for (const slot of [...slots].sort((a, b) => a.position - b.position)) {
    if (slot.card) ids.add(slot.card.id)
  }
  return [...ids]
}

/** The pages to offer: every page up to the last filled one, plus one empty page after it
 * (so there is always somewhere to add a card), never past the slot cap. An empty binder has
 * one page. */
export function pageCount(positions: readonly number[], rows: number, cols: number): number {
  const last = positions.reduce((max, p) => Math.max(max, p), -1)
  const wanted = last < 0 ? 1 : pageOf(last, rows, cols) + 2
  return Math.min(wanted, maxPages(rows, cols))
}

/** The pages that hold cards: every page up to the last filled one (the spread's extra empty
 * page is not counted — and, at the slot cap, may not exist). An empty binder reads one. */
export function filledPageCount(positions: readonly number[], rows: number, cols: number): number {
  const last = positions.reduce((max, p) => Math.max(max, p), -1)
  return last < 0 ? 1 : pageOf(last, rows, cols) + 1
}

/** The slot positions on a page, in reading order; slots past the cap are dropped. */
export function pagePositions(page: number, rows: number, cols: number): number[] {
  const size = pageSize(rows, cols)
  const start = page * size
  const out: number[] = []
  for (let i = 0; i < size && start + i < BINDER_MAX_SLOTS; i++) out.push(start + i)
  return out
}

/** The first page of the spread a page sits in, when `perView` pages show at once (an open
 * binder shows pages 0–1, 2–3, …). */
export function spreadStart(page: number, perView: number): number {
  const n = Math.max(1, perView)
  return page - (page % n)
}

/** Clamp a page index into `0..count`. */
export function clampPage(page: number, count: number): number {
  if (!Number.isFinite(page)) return 0
  return Math.min(Math.max(0, Math.trunc(page)), Math.max(0, count - 1))
}

/** Read a human (1-based) `?page=` value into a 0-based page, or 0. */
export function pageFromQuery(raw: unknown): number {
  const value = Array.isArray(raw) ? raw[0] : raw
  if (typeof value !== 'string' || !/^\d+$/.test(value)) return 0
  return Math.max(0, Number(value) - 1)
}

/** The lowest free slot at or after `from`, or `null` when the binder is full from there.
 * Wraps to the start when nothing is free after `from`. */
export function nextFreeSlot(occupied: ReadonlySet<number>, from = 0): number | null {
  for (let p = Math.max(0, from); p < BINDER_MAX_SLOTS; p++) if (!occupied.has(p)) return p
  for (let p = 0; p < Math.min(from, BINDER_MAX_SLOTS); p++) if (!occupied.has(p)) return p
  return null
}

/** The distinct 1-based page numbers a set of positions spans, ascending — the card page's
 * "page 3, 5" wording. */
export function pagesLabel(positions: readonly number[], rows: number, cols: number): number[] {
  return [...new Set(positions.map((p) => pageOf(p, rows, cols) + 1))].sort((a, b) => a - b)
}

/** A card's width over its height (63 × 88 mm, the pocket's 61/85 as drawn). */
export const CARD_ASPECT = 61 / 85
/** The binder form's page miniature: the fixed square (px) it is drawn in, and the page's
 * own geometry (px) — its border, its padding and the gap between pockets. */
export const MINIATURE_BOX = 96
export const MINIATURE_BORDER = 1
export const MINIATURE_PADDING = 4
export const MINIATURE_GAP = 2

export interface PageMiniature {
  /** One pocket, px; `cellWidth / cellHeight` is always `CARD_ASPECT`. */
  cellWidth: number
  cellHeight: number
  /** The whole page (border included), px; never more than the box on either side. */
  width: number
  height: number
}

/** The largest page of `rows × cols` card-shaped pockets that fits a `box`-px square, so the
 * miniature's footprint never depends on the shape (a 6 × 1 page is a tall strip, a 1 × 6 a
 * wide one, both inside the same box — nothing beside it moves as the shape changes). */
export function pageMiniature(rows: number, cols: number, box = MINIATURE_BOX): PageMiniature {
  const r = Math.max(1, rows)
  const c = Math.max(1, cols)
  const inset = 2 * (MINIATURE_BORDER + MINIATURE_PADDING)
  const byWidth = (box - inset - (c - 1) * MINIATURE_GAP) / c
  const byHeight = ((box - inset - (r - 1) * MINIATURE_GAP) / r) * CARD_ASPECT
  const cellWidth = Math.max(0, Math.min(byWidth, byHeight))
  const cellHeight = cellWidth / CARD_ASPECT
  return {
    cellWidth,
    cellHeight,
    width: inset + c * cellWidth + (c - 1) * MINIATURE_GAP,
    height: inset + r * cellHeight + (r - 1) * MINIATURE_GAP,
  }
}

/** Which finishes a printing can be placed in, read off its prices (the shared `Card` carries
 * no finish list): a finish with a price exists; an entirely unpriced printing offers both,
 * since nothing says otherwise. */
export function placeableFinishes(card: Pick<Card, 'prices'>): { regular: boolean; foil: boolean } {
  const { usd, usd_foil, usd_etched } = card.prices
  if (!usd && !usd_foil && !usd_etched) return { regular: true, foil: true }
  return { regular: !!usd, foil: !!usd_foil || !!usd_etched }
}
