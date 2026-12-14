import type { PlayCardView, PlayZone } from '@/lib/api/play'
import { PLAY_CARD_ASPECT, clampFraction, type PlayPoint, type PlayRect } from '@/lib/playTable'

/**
 * The pure half of multi-select on the play table: which cards a seat may select at all, and
 * which battlefield cards a drag rectangle (the marquee) covers.
 *
 * Everything is in the battlefield's own 0..1 fractions — the coordinate space the wire stores
 * positions in and `pointToFraction` resolves pointers to — so the geometry is testable with
 * no layout engine, and a board drawn at any size agrees with itself.
 */

/** The zones a selection may live in. Never the library: its order is the secret. */
export type PlaySelectZone = Exclude<PlayZone, 'library'>

/**
 * The zone a card may be selected in by `seatId`, or null when it may not be selected at all.
 *
 * The engine's own ownership rule, read the other way round: a battlefield card is acted on by
 * its **controller**, every other zone by its **owner** — and a library card is never
 * addressable. A spectator (`seatId === null`) selects nothing.
 */
export function selectableZone(card: PlayCardView, seatId: number | null): PlaySelectZone | null {
  if (seatId === null) return null
  if (card.zone === 'library') return null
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

/**
 * Half a card's footprint on a board, in board fractions.
 *
 * A card's width is a share of the board's width (`cardWidth`, e.g. `'9.5%'`) and its height
 * follows from the 61:85 aspect in *pixels* — so in fractions of the board's height it depends
 * on the board's own aspect. A tapped card turns ninety degrees, which swaps the two.
 */
export function cardHalfExtent(
  board: Pick<PlayRect, 'width' | 'height'>,
  cardWidth: string,
  tapped: boolean,
): { halfW: number; halfH: number } {
  const parsed = Number.parseFloat(cardWidth)
  const widthFrac = (Number.isFinite(parsed) && parsed > 0 ? parsed : 9.5) / 100
  const heightFrac =
    board.height > 0 ? (widthFrac * board.width * PLAY_CARD_ASPECT) / board.height : widthFrac
  const halfW = widthFrac / 2
  const halfH = heightFrac / 2
  if (!tapped) return { halfW, halfH }
  // Turned: the card's height now runs along the board's x axis, measured in pixels.
  const ratio = board.height > 0 && board.width > 0 ? board.height / board.width : 1
  return { halfW: halfH * ratio, halfH: halfW / ratio }
}

/** One battlefield card as the marquee sees it: its centre and its half footprint. */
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
