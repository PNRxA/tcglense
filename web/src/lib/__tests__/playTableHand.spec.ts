import { describe, expect, it } from 'vitest'
import {
  handIsRevealed,
  handMenuAction,
  handMenuItems,
  handVisibility,
  seatName,
  shareTargets,
  shownSeats,
  shownTo,
  shownToLabel,
  visibleHandCards,
} from '@/lib/playTableHand'
import type { PlayCardView } from '@/lib/api/play'

function card(id: number, overrides: Partial<PlayCardView> = {}): PlayCardView {
  return {
    id,
    def: null,
    owner: 1,
    controller: 1,
    zone: 'hand',
    tapped: false,
    face_down: false,
    face_index: 0,
    revealed: false,
    counters: {},
    x: 0,
    y: 0,
    attached_to: null,
    power_toughness: null,
    shown_to: [],
    commander_casts: 0,
    visible_to: null,
    ...overrides,
  }
}

const SEATS = [
  { id: 1, name: 'Ana' },
  { id: 2, name: 'Bo' },
  { id: 3, name: 'Cy' },
]

describe('visibleHandCards', () => {
  it('resolves the seat hand ids in order, skipping unknown ids and cards that left the hand', () => {
    const cards = new Map([
      [10, card(10)],
      [11, card(11, { zone: 'battlefield' })],
      [12, card(12)],
    ])
    const out = visibleHandCards({ hand: [12, 99, 11, 10] }, (id) => cards.get(id))
    expect(out.map((c) => c.id)).toEqual([12, 10])
  })

  it('answers nothing for a seat with no hand list', () => {
    expect(visibleHandCards({ hand: null }, () => card(1))).toEqual([])
  })
})

describe('handVisibility', () => {
  it('calls a revealed card revealed, even when it is also shown to me', () => {
    expect(handVisibility(card(1, { revealed: true, shown_to: [2] }), 2)).toBe('revealed')
  })

  it('calls a card shown to me alone shown', () => {
    expect(handVisibility(card(1, { shown_to: [2] }), 2)).toBe('shown')
  })

  it('never calls a private show visible to a spectator or another seat', () => {
    expect(handVisibility(card(1, { shown_to: [2] }), null)).toBeNull()
    expect(handVisibility(card(1, { shown_to: [2] }), 3)).toBeNull()
    expect(handVisibility(card(1), 2)).toBeNull()
  })
})

describe('hand summaries', () => {
  it('knows whether any card is revealed', () => {
    expect(handIsRevealed([card(1), card(2, { revealed: true })])).toBe(true)
    expect(handIsRevealed([card(1)])).toBe(false)
  })

  it('lists every seat any card is shown to, once, first-shown first', () => {
    expect(shownSeats([card(1, { shown_to: [3] }), card(2, { shown_to: [2, 3] })])).toEqual([3, 2])
  })

  it('offers every other seat as a target, and none to a spectator', () => {
    expect(shareTargets(SEATS, 1)).toEqual([
      { id: 2, name: 'Bo' },
      { id: 3, name: 'Cy' },
    ])
    expect(shareTargets(SEATS, null)).toEqual([])
  })

  it('names the seats a card is shown to', () => {
    expect(shownToLabel([2, 3], SEATS)).toBe('Shown to Bo, Cy')
    expect(seatName(SEATS, 9)).toBe('a player who left')
  })
})

describe('handMenuItems', () => {
  const targets = shareTargets(SEATS, 1)

  it('offers reveal and a show per seat for a plain hand', () => {
    expect(handMenuItems([card(1), card(2)], targets, SEATS)).toEqual([
      { kind: 'reveal_hand', label: 'Reveal hand' },
      { kind: 'show_hand', seat: 2, label: 'Show hand to Bo' },
      { kind: 'show_hand', seat: 3, label: 'Show hand to Cy' },
    ])
  })

  it('offers hide once anything is revealed, and stop-showing per seat that sees the hand', () => {
    const items = handMenuItems(
      [card(1, { revealed: true }), card(2, { shown_to: [3] })],
      targets,
      SEATS,
    )
    // Partly revealed: card 2 is not revealed yet, so revealing the hand is still a change.
    expect(items.map((item) => item.label)).toEqual([
      'Reveal hand',
      'Hide hand',
      'Show hand to Bo',
      'Show hand to Cy',
      'Stop showing to Cy',
    ])
  })

  it('does not offer "Reveal hand" once every card of the hand is revealed', () => {
    // The server refuses that reveal as a no-op ("your hand is already revealed").
    const items = handMenuItems(
      [card(1, { revealed: true }), card(2, { revealed: true })],
      targets,
      SEATS,
    )
    expect(items.map((item) => item.label)).toEqual([
      'Hide hand',
      'Show hand to Bo',
      'Show hand to Cy',
    ])
  })

  it('offers nothing for an empty hand', () => {
    expect(handMenuItems([], targets, SEATS)).toEqual([])
  })

  it('offers "Show hand to" a seat only while some hand card is not shown to it yet', () => {
    // Every card already shown to Bo: the server would refuse a show to Bo, so none is offered.
    const allToBo = handMenuItems(
      [card(1, { shown_to: [2] }), card(2, { shown_to: [2, 3] })],
      targets,
      SEATS,
    )
    expect(allToBo.map((item) => item.label)).toEqual([
      'Reveal hand',
      'Show hand to Cy',
      'Stop showing to Bo',
      'Stop showing to Cy',
    ])
    // One card not yet shown to Cy is enough to offer it.
    const labels = handMenuItems(
      [card(1, { shown_to: [2, 3] }), card(2, { shown_to: [2] })],
      targets,
      SEATS,
    ).map((item) => item.label)
    expect(labels).toContain('Show hand to Cy')
    expect(labels).not.toContain('Show hand to Bo')
  })

  it('maps each entry onto exactly one wire action', () => {
    expect(handMenuAction({ kind: 'reveal_hand', label: '' })).toEqual({
      type: 'reveal_hand',
      revealed: true,
    })
    expect(handMenuAction({ kind: 'hide_hand', label: '' })).toEqual({
      type: 'reveal_hand',
      revealed: false,
    })
    expect(handMenuAction({ kind: 'show_hand', seat: 2, label: '' })).toEqual({
      type: 'show_hand',
      seat: 2,
      cards: null,
      shown: true,
    })
    expect(handMenuAction({ kind: 'unshow_hand', seat: 3, label: '' })).toEqual({
      type: 'show_hand',
      seat: 3,
      cards: null,
      shown: false,
    })
  })
})

describe('shownTo', () => {
  it('reads a card from an older server, with no shown_to at all, as shown to nobody', () => {
    const old = card(1) as Partial<PlayCardView>
    delete old.shown_to
    expect(shownTo(old)).toEqual([])
    expect(handVisibility(old as PlayCardView, 2)).toBeNull()
    expect(shownSeats([old as PlayCardView])).toEqual([])
    expect(handMenuItems([old as PlayCardView], shareTargets(SEATS, 1), SEATS)).toHaveLength(3)
    expect(shownTo(card(2, { shown_to: [3] }))).toEqual([3])
  })
})
