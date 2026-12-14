import type { PlayCardView, PlayZone } from '@/lib/api/play'
import { clampFraction, type PlayPoint } from '@/lib/playTable'

/**
 * The pure half of multi-select on the play table: which cards a seat may select at all, and
 * which battlefield cards a drag rectangle (the marquee) covers.
 *
 * Everything is in the battlefield's own 0..1 fractions — the coordinate space the wire stores
 * positions in and `pointToFraction` resolves pointers to — so the geometry is testable with
 * no layout engine, and a board drawn at any size agrees with itself.
 */

/**
 * The zones a selection may live in. Never the library (its order is the secret — a revealed
 * top card included, which stays peek-only), and never the sideboard: it is a private zone
 * outside the game whose moves are one deliberate card at a time, so batches neither start
 * nor end there.
 */
export type PlaySelectZone = Exclude<PlayZone, 'library' | 'sideboard'>

/**
 * The zone a card may be selected in by `seatId`, or null when it may not be selected at all.
 *
 * The engine's own ownership rule, read the other way round: a battlefield card is acted on by
 * its **controller**, every other zone by its **owner** — and a library card is never
 * addressable. A spectator (`seatId === null`) selects nothing.
 */
export function selectableZone(card: PlayCardView, seatId: number | null): PlaySelectZone | null {
  if (seatId === null) return null
  if (card.zone === 'library' || card.zone === 'sideboard') return null
  if (card.zone === 'battlefield') return card.controller === seatId ? 'battlefield' : null
  return card.owner === seatId ? card.zone : null
}

/** An axis-aligned rectangle in battlefield fractions. */
export interface PlayFractionRect {
  left: number
  top: number
  right: number
  bottom: number
}

/** The rectangle two drag corners span, in either direction, clamped to the board. */
export function marqueeRect(a: PlayPoint, b: PlayPoint): PlayFractionRect {
  return {
    left: clampFraction(Math.min(a.x, b.x)),
    top: clampFraction(Math.min(a.y, b.y)),
    right: clampFraction(Math.max(a.x, b.x)),
    bottom: clampFraction(Math.max(a.y, b.y)),
  }
}

/** One battlefield card as the marquee sees it: its drawn centre and half footprint (`drawnCardBox`). */
export interface PlayMarqueeItem {
  id: number
  x: number
  y: number
  halfW: number
  halfH: number
}

/**
 * The ids whose card box overlaps `rect` — a touch is enough, as in every file manager: making
 * a player swallow a whole card to select it turns the marquee into a precision tool.
 *
 * A degenerate rectangle (a click that never travelled) covers nothing, so "click on empty
 * space" stays a clear rather than selecting whatever happens to sit under the pointer.
 */
export function marqueeHits(items: PlayMarqueeItem[], rect: PlayFractionRect): number[] {
  if (rect.right <= rect.left || rect.bottom <= rect.top) return []
  const out: number[] = []
  for (const item of items) {
    const overlaps =
      item.x + item.halfW >= rect.left &&
      item.x - item.halfW <= rect.right &&
      item.y + item.halfH >= rect.top &&
      item.y - item.halfH <= rect.bottom
    if (overlaps) out.push(item.id)
  }
  return out
}
