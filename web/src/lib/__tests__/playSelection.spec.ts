import { describe, expect, it } from 'vitest'
import { marqueeHits, marqueeRect, selectableZone, type PlayMarqueeItem } from '@/lib/playSelection'
import { cardPlacement, drawnCardBox } from '@/lib/playTable'
import type { PlayCardView, PlayZone } from '@/lib/api/play'

function card(
  zone: PlayZone,
  owner: number,
  controller = owner,
  overrides: Partial<PlayCardView> = {},
): PlayCardView {
  return {
    id: 1,
    def: null,
    owner,
    controller,
    zone,
    tapped: false,
    face_down: false,
    face_index: 0,
    revealed: false,
    shown_to: [],
    counters: {},
    x: 0.5,
    y: 0.5,
    attached_to: null,
    power_toughness: null,
    commander_casts: 0,
    visible_to: null,
    ...overrides,
  }
}

describe('selectableZone', () => {
  it('selects my battlefield by controller and my other zones by owner', () => {
    expect(selectableZone(card('battlefield', 1), 1)).toBe('battlefield')
    // A permanent I borrowed is mine to act on; one I lent out is not.
    expect(selectableZone(card('battlefield', 2, 1), 1)).toBe('battlefield')
    expect(selectableZone(card('battlefield', 1, 2), 1)).toBeNull()
    for (const zone of ['hand', 'graveyard', 'exile', 'command'] as const) {
      expect(selectableZone(card(zone, 1), 1)).toBe(zone)
      expect(selectableZone(card(zone, 2), 1)).toBeNull()
    }
  })

  it('never selects a library card (a revealed top included) or a sideboard card', () => {
    expect(selectableZone(card('library', 1), 1)).toBeNull()
    expect(selectableZone(card('sideboard', 1), 1)).toBeNull()
  })

  it('selects nothing for a spectator', () => {
    expect(selectableZone(card('battlefield', 1), null)).toBeNull()
    expect(selectableZone(card('hand', 1), null)).toBeNull()
  })
})

describe('marqueeRect', () => {
  it('spans two corners in either direction, clamped to the board', () => {
    expect(marqueeRect({ x: 0.6, y: 0.7 }, { x: 0.2, y: 0.1 })).toEqual({
      left: 0.2,
      top: 0.1,
      right: 0.6,
      bottom: 0.7,
    })
    expect(marqueeRect({ x: -0.5, y: 0.5 }, { x: 1.5, y: 2 })).toEqual({
      left: 0,
      top: 0.5,
      right: 1,
      bottom: 1,
    })
  })
})

describe('drawnCardBox', () => {
  const board = { width: 1000, height: 500 }
  const at = (x: number, y: number, tapped = false) => drawnCardBox(x, y, tapped, '10%', board)

  it('measures a card in board fractions, its height following the board aspect', () => {
    // A 1000×500 board, cards 10% wide: 100px × ~139px → 0.05 × ~0.139 half extents.
    const upright = at(0.5, 0.5)
    expect(upright.halfW).toBeCloseTo(0.05)
    expect(upright.halfH).toBeCloseTo((100 * (85 / 61)) / 2 / 500)
  })

  it('swaps the footprint of a tapped card', () => {
    const upright = at(0.5, 0.5)
    const tapped = at(0.5, 0.5, true)
    // In pixels the turned card is as wide as the upright one is tall, and vice versa.
    expect(tapped.halfW * board.width).toBeCloseTo(upright.halfH * board.height)
    expect(tapped.halfH * board.height).toBeCloseTo(upright.halfW * board.width)
  })

  it('insets an edge card exactly as cardPlacement draws it', () => {
    // A card at x = 0 is drawn 0..0.1 (flush with the edge), not half off the board.
    const edge = at(0, 1)
    expect(edge.x).toBeCloseTo(edge.halfW)
    expect(edge.y).toBeCloseTo(1 - edge.halfH)
    // The same inset `cardPlacement` writes as CSS: `clamp(5cqw, 0%, …)`.
    expect(cardPlacement(0, 1, false, '10%').left).toBe('clamp(5cqw, 0%, calc(100% - 5cqw))')
    // A card well inside the board is left where the wire put it.
    expect(at(0.3, 0.5)).toMatchObject({ x: 0.3, y: 0.5 })
  })

  it('reads an unparseable width as the default 9.5%', () => {
    expect(drawnCardBox(0.5, 0.5, false, 'wide', board).halfW).toBeCloseTo(0.0475)
  })
})

describe('marqueeHits', () => {
  const item = (id: number, x: number, y: number): PlayMarqueeItem => ({
    id,
    x,
    y,
    halfW: 0.05,
    halfH: 0.1,
  })
  const items = [item(1, 0.2, 0.2), item(2, 0.5, 0.5), item(3, 0.9, 0.9)]

  it('selects every card whose box the rectangle touches', () => {
    expect(marqueeHits(items, { left: 0.1, top: 0.1, right: 0.55, bottom: 0.55 })).toEqual([1, 2])
    // Overlapping the edge of a card's box is enough — its centre needn't be inside.
    expect(marqueeHits(items, { left: 0.26, top: 0.26, right: 0.3, bottom: 0.3 })).toEqual([])
    expect(marqueeHits(items, { left: 0.24, top: 0.29, right: 0.3, bottom: 0.3 })).toEqual([1])
    expect(marqueeHits(items, { left: 0.84, top: 0.0, right: 1, bottom: 1 })).toEqual([3])
  })

  it('covers nothing with a rectangle of no area (a click, not a drag)', () => {
    expect(marqueeHits(items, { left: 0.5, top: 0.5, right: 0.5, bottom: 0.5 })).toEqual([])
    expect(marqueeHits(items, { left: 0.2, top: 0.2, right: 0.2, bottom: 0.6 })).toEqual([])
  })
})
