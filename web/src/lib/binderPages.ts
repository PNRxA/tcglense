// A binder's page maths, pure. The server stores only a linear 0-based slot `position`; a
// page is `floor(position / (rows * cols))`, derived here, so re-shaping a binder reflows its
// pages without moving a card (`docs/invariants.md` § Binders). A binder may also have a front
// cover of `cover_slots` display pockets at **negative** positions (pocket `i`, 0-based, is
// `-(i + 1)`): the cover is one view before page 1 (`COVER_PAGE`), never a numbered page, and
// every page-derivation here reads page slots only.

import type { BinderDetail, Card } from '@/lib/api'

/** Slots per binder (`MAX_BINDER_SLOTS`): positions are `0..BINDER_MAX_SLOTS`. */
export const BINDER_MAX_SLOTS = 1080
/** Rows/cols bounds, both dimensions. */
export const BINDER_MIN_DIM = 1
export const BINDER_MAX_DIM = 6
export const BINDER_DEFAULT_DIM = 3
export const BINDER_MAX_NAME = 200
export const BINDER_MAX_DESCRIPTION = 2000

/** Display pockets a front cover may have (`MAX_BINDER_COVER_SLOTS`); 0 = no cover. */
export const BINDER_MAX_COVER_SLOTS = 12
/** The view a cover position sits in — the binder's front cover, before page 0. Every page
 * index is `>= 0`, so the sentinel can never be mistaken for one. */
export const COVER_PAGE = -1

/** Whether `position` is a cover pocket (negative), not a page slot. */
export function isCoverPosition(position: number): boolean {
  return position < 0
}

/** The cover's positions in pocket order: `-1, -2, …, -n` (`n` clamped to the bounds). */
export function coverPositions(coverSlots: number): number[] {
  const n = Math.min(BINDER_MAX_COVER_SLOTS, Math.max(0, Math.trunc(coverSlots) || 0))
  return Array.from({ length: n }, (_, i) => -(i + 1))
}

/** A cover position's 1-based pocket number (`-1` → 1). */
export function coverPocketNumber(position: number): number {
  return -position
}

/** The cover's column count: up to three pockets sit in one row; more make a near-square
 * grid (4 → 2 × 2, 5–6 → 3 columns, 7–9 → 3 × 3, 10–12 → 4 columns). */
export function coverColumns(coverSlots: number): number {
  const n = Math.max(1, Math.trunc(coverSlots) || 0)
  return n <= 3 ? n : Math.ceil(Math.sqrt(n))
}

/** The cover's row count under `coverColumns`. */
export function coverRows(coverSlots: number): number {
  const n = Math.max(1, Math.trunc(coverSlots) || 0)
  return Math.ceil(n / coverColumns(n))
}

/** One page's share of the front cover (rem): `BinderSpread`'s 9.5rem a column, ~14rem a row
 * of pockets + caption. */
export const COVER_PAGE_COLUMN_REM = 9.5
export const COVER_PAGE_ROW_REM = 14
/** The narrowest cover (rem, before the spine), so even a 1 × 1 page has a readable one. */
export const COVER_MIN_WIDTH_REM = 19
/** What the display window needs per pocket column / row (rem) and around them (title,
 * padding, window frame), so a small page with many pockets grows rather than shrinking its
 * pockets to stamps — ~6rem a pocket on desktop. */
export const COVER_WINDOW_COLUMN_REM = 6.5
export const COVER_WINDOW_ROW_REM = 10
export const COVER_WINDOW_EXTRA_WIDTH_REM = 5
export const COVER_WINDOW_EXTRA_HEIGHT_REM = 4
/** The cover's chrome (rem): the spine across, the header band down. */
export const COVER_SPINE_REM = 2
export const COVER_HEADER_REM = 3.5
/** The cover's aspect (width / height) stays within book-like bounds. */
export const COVER_MIN_ASPECT = 0.62
export const COVER_MAX_ASPECT = 1.25
/** The display window's geometry (rem), shared by `BinderCoverPage`'s grid and
 * `coverPocketWidth`: pocket gap, the window's padding (both sides), a pocket's caption row,
 * and the cap that keeps a lone pocket a large card, not a poster. */
export const COVER_WINDOW_GAP_REM = 0.5
export const COVER_WINDOW_PAD_REM = 1
export const COVER_POCKET_CAPTION_REM = 1.4
export const COVER_MAX_POCKET_REM = 12

export interface CoverFootprint {
  /** The cover's max width (rem, spine included). */
  width: number
  /** The height it is sized for (rem) — the drawn height is `width / aspect`. */
  height: number
  /** Width over height, clamped to `COVER_MIN_ASPECT..COVER_MAX_ASPECT`. */
  aspect: number
}

/** The front cover's footprint: near one page of the binder, so turning to page 1 doesn't
 * jump, but never smaller than its own display window of `coverSlots` pockets needs — a small
 * page (1 × 1, 1 × 2) with many pockets grows the cover instead of shrinking the pockets. */
export function coverFootprint(rows: number, cols: number, coverSlots: number): CoverFootprint {
  const c = coverColumns(coverSlots)
  const r = coverRows(coverSlots)
  const width =
    Math.max(
      Math.max(1, cols) * COVER_PAGE_COLUMN_REM,
      COVER_MIN_WIDTH_REM,
      c * COVER_WINDOW_COLUMN_REM + COVER_WINDOW_EXTRA_WIDTH_REM,
    ) + COVER_SPINE_REM
  const height =
    Math.max(
      Math.max(1, rows) * COVER_PAGE_ROW_REM,
      r * COVER_WINDOW_ROW_REM + COVER_WINDOW_EXTRA_HEIGHT_REM,
    ) + COVER_HEADER_REM
  const aspect = Math.min(COVER_MAX_ASPECT, Math.max(COVER_MIN_ASPECT, width / height))
  return { width, height, aspect }
}

/** A cover pocket's width (rem) inside a display window of `windowWidth × windowHeight` rem
 * (the container `BinderCoverPage`'s grid measures): the largest card-shaped pocket fitting
 * both axes, capped at `COVER_MAX_POCKET_REM` — the component's CSS `min()`, in numbers. */
export function coverPocketWidth(
  windowWidth: number,
  windowHeight: number,
  coverSlots: number,
): number {
  const c = coverColumns(coverSlots)
  const r = coverRows(coverSlots)
  const byWidth = (windowWidth - COVER_WINDOW_PAD_REM - (c - 1) * COVER_WINDOW_GAP_REM) / c
  const byHeight =
    ((windowHeight - COVER_WINDOW_PAD_REM - (r - 1) * COVER_WINDOW_GAP_REM) / r -
      COVER_POCKET_CAPTION_REM) *
    CARD_ASPECT
  return Math.max(0, Math.min(COVER_MAX_POCKET_REM, byWidth, byHeight))
}

/** A slot's name for a sentence: "slot 4" for a page slot, "cover pocket 2" for the cover. */
export function slotName(position: number): string {
  return isCoverPosition(position)
    ? `cover pocket ${coverPocketNumber(position)}`
    : `slot ${position + 1}`
}

/** The next free cover pocket after `after` (a cover position; none = from the first),
 * wrapping round the cover, or `null` when every pocket is used. */
export function nextFreeCoverPocket(
  occupied: ReadonlySet<number>,
  coverSlots: number,
  after?: number,
): number | null {
  const cover = coverPositions(coverSlots)
  const from = after == null ? 0 : cover.indexOf(after) + 1
  for (let i = 0; i < cover.length; i++) {
    const p = cover[(from + i) % cover.length]!
    if (!occupied.has(p)) return p
  }
  return null
}

/** Slots on one page. */
export function pageSize(rows: number, cols: number): number {
  return Math.max(1, rows) * Math.max(1, cols)
}

/** The 0-based page a slot sits on — `COVER_PAGE` for a cover pocket. */
export function pageOf(position: number, rows: number, cols: number): number {
  if (isCoverPosition(position)) return COVER_PAGE
  return Math.floor(position / pageSize(rows, cols))
}

/** How many pages the binder could ever have at this shape (the slot cap, rounded up). */
export function maxPages(rows: number, cols: number): number {
  return Math.ceil(BINDER_MAX_SLOTS / pageSize(rows, cols))
}

/** Every slot in use — filled or reserved (a gap: an import's or reserved by hand), cover
 * pockets included. The page count and the last page read these (ignoring the cover), so a
 * trailing run of gaps is reachable; and a slot picked for a new card skips them (a gap waits
 * for its own printing). A public read carries no reservations. */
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
 * one page. Cover positions (negative) never count — the `-1` seed already ignores them.
 * `reach` (a page slot; none = `null`) widens that to the page it sits on — while a landing spot
 * is being picked, the furthest one it may take — still never past the slot cap. */
export function pageCount(
  positions: readonly number[],
  rows: number,
  cols: number,
  reach: number | null = null,
): number {
  const last = positions.reduce((max, p) => Math.max(max, p), -1)
  const wanted = last < 0 ? 1 : pageOf(last, rows, cols) + 2
  const reached = reach != null && reach >= 0 ? pageOf(reach, rows, cols) + 1 : 0
  return Math.min(Math.max(wanted, reached), maxPages(rows, cols))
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

/** The view a binder opens on with no `?page=`: its cover when it has one, else page 0. */
export function landingPage(coverSlots: number): number {
  return coverSlots > 0 ? COVER_PAGE : 0
}

/** Read a `?page=` value — a human (1-based) page number, or `cover` — into a 0-based page or
 * `COVER_PAGE`. Absent or unreadable = the landing view (`landingPage`); `cover` on a binder
 * without one falls back to page 0. */
export function pageFromQuery(raw: unknown, coverSlots = 0): number {
  const value = Array.isArray(raw) ? raw[0] : raw
  if (value === 'cover') return coverSlots > 0 ? COVER_PAGE : 0
  if (typeof value !== 'string' || !/^\d+$/.test(value)) return landingPage(coverSlots)
  return Math.max(0, Number(value) - 1)
}

/** The `?page=` value that opens `page` (0-based, or `COVER_PAGE`): `undefined` for the
 * binder's landing view, `cover` for the cover, else the 1-based number — so page 1 of a binder
 * with a cover is an explicit `?page=1`. */
export function pageQueryValue(page: number, coverSlots: number): string | undefined {
  if (page === landingPage(coverSlots) || (page === COVER_PAGE && coverSlots <= 0)) {
    return undefined
  }
  return page === COVER_PAGE ? 'cover' : String(page + 1)
}

/** The lowest free slot at or after `from`, or `null` when the binder is full from there.
 * Wraps to the start when nothing is free after `from`. */
export function nextFreeSlot(occupied: ReadonlySet<number>, from = 0): number | null {
  for (let p = Math.max(0, from); p < BINDER_MAX_SLOTS; p++) if (!occupied.has(p)) return p
  for (let p = 0; p < Math.min(from, BINDER_MAX_SLOTS); p++) if (!occupied.has(p)) return p
  return null
}

/** The distinct 1-based page numbers a set of positions spans, ascending — the card page's
 * "page 3, 5" wording. Cover positions are not pages and are left out (`placesText`). */
export function pagesLabel(positions: readonly number[], rows: number, cols: number): number[] {
  const pages = positions.filter((p) => !isCoverPosition(p)).map((p) => pageOf(p, rows, cols) + 1)
  return [...new Set(pages)].sort((a, b) => a - b)
}

/** Where a set of positions sits, worded: "cover", "page 3", "pages 1, 2", "cover, page 3, 5". */
export function placesText(positions: readonly number[], rows: number, cols: number): string {
  const parts: string[] = []
  if (positions.some(isCoverPosition)) parts.push('cover')
  const pages = pagesLabel(positions, rows, cols)
  if (pages.length) parts.push(`${pages.length === 1 ? 'page' : 'pages'} ${pages.join(', ')}`)
  return parts.join(', ')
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
