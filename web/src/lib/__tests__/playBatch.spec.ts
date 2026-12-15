import { describe, expect, it } from 'vitest'
import {
  MAX_BATCH_CARDS,
  PLAY_ZONE_VERBS,
  batchActionsFor,
  batchMoveTarget,
  chunkIds,
  confirmText,
  counterCardsFrames,
  moveCardsFrames,
  tapCardsFrames,
  zoneVerbCards,
  zoneVerbFrames,
  type PlayZoneVerbContext,
} from '@/lib/playBatch'
import type { PlayCardView, PlaySeatSnapshot } from '@/lib/api/play'
import { MAX_CARD_COUNTERS } from '@/lib/playCounters'

function card(id: number, overrides: Partial<PlayCardView> = {}): PlayCardView {
  return {
    id,
    def: {
      card_id: `c${id}`,
      game: 'mtg',
      name: `Card ${id}`,
      faces: [],
      back_image: false,
      has_image: true,
      colors: [],
      cmc: null,
      is_commander: false,
      is_token: false,
      is_companion: false,
      is_sideboard: false,
    },
    owner: 1,
    controller: 1,
    zone: 'battlefield',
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

function token(id: number): PlayCardView {
  const base = card(id)
  return { ...base, def: { ...base.def!, is_token: true } }
}

const range = (from: number, count: number) => Array.from({ length: count }, (_, i) => from + i)

describe('chunking', () => {
  it('splits at the engine cap, in order', () => {
    expect(MAX_BATCH_CARDS).toBe(400)
    const chunks = chunkIds(range(1, 901))
    expect(chunks.map((chunk) => chunk.length)).toEqual([400, 400, 101])
    expect(chunks.flat()).toEqual(range(1, 901))
    expect(chunkIds([])).toEqual([])
  })

  it('moves a set within the cap as exactly one frame', () => {
    expect(moveCardsFrames([3, 1, 2], 'graveyard', 'top')).toEqual([
      {
        type: 'move_cards',
        cards: [3, 1, 2],
        zone: 'graveyard',
        placement: 'top',
        face_down: null,
      },
    ])
  })

  it('sends top-placed chunks last-first, so the pile ends in the order given', () => {
    const frames = moveCardsFrames(range(1, 450), 'library', 'top')
    expect(frames).toHaveLength(2)
    // Each later frame lands on top of the one before: the first 400 must arrive last.
    expect(frames.map((f) => (f as { cards: number[] }).cards[0])).toEqual([401, 1])
  })

  it('sends bottom-placed chunks in order', () => {
    const frames = moveCardsFrames(range(1, 450), 'library', 'bottom')
    expect(frames.map((f) => (f as { cards: number[] }).cards[0])).toEqual([1, 401])
  })

  it('chunks counters past the cap too', () => {
    const frames = counterCardsFrames(
      range(1, 401).map((id) => card(id)),
      '+1/+1',
      1,
    )
    expect(frames).toHaveLength(2)
    expect(frames[0]).toEqual({
      type: 'counter_cards',
      cards: range(1, 400),
      name: '+1/+1',
      delta: 1,
    })
  })
})

describe('never a no-op frame', () => {
  it('removes a counter only from the cards that carry one, and sends nothing if none do', () => {
    const cards = [
      card(1, { counters: { charge: 2 } }),
      card(2),
      card(3, { counters: { charge: 1 } }),
    ]
    expect(counterCardsFrames(cards, 'charge', -1)).toEqual([
      { type: 'counter_cards', cards: [1, 3], name: 'charge', delta: -1 },
    ])
    expect(counterCardsFrames([card(2)], 'charge', -1)).toEqual([])
    // Adding needs no counter already there.
    expect(counterCardsFrames([card(2)], 'charge', 1)).toHaveLength(1)
  })

  it('never sends an empty tap batch: an all-tapped set untaps, an empty set sends nothing', () => {
    const tapped = [card(1, { tapped: true }), card(2, { tapped: true })]
    expect(tapCardsFrames(tapped)).toEqual([{ type: 'tap_cards', cards: [1, 2], tapped: false }])
    expect(tapCardsFrames([])).toEqual([])
    for (const frame of tapCardsFrames([card(1), card(2, { tapped: true })])) {
      expect((frame as { cards: number[] }).cards.length).toBeGreaterThan(0)
    }
  })
})

describe('the mixed tap rule', () => {
  it('taps everything when anything is untapped, naming only what changes', () => {
    const cards = [card(1, { tapped: true }), card(2), card(3)]
    expect(tapCardsFrames(cards)).toEqual([{ type: 'tap_cards', cards: [2, 3], tapped: true }])
  })

  it('untaps everything when everything is tapped', () => {
    const cards = [card(1, { tapped: true }), card(2, { tapped: true })]
    expect(tapCardsFrames(cards)).toEqual([{ type: 'tap_cards', cards: [1, 2], tapped: false }])
  })
})

describe('whole-zone verbs', () => {
  const cards = new Map<number, PlayCardView>([
    [11, card(11)],
    [12, token(12)],
    [13, token(13)],
    [14, card(14, { owner: 2 })],
  ])
  const seat = {
    id: 1,
    hand: [1, 2, 3],
    battlefield: [11, 12, 13, 14],
    graveyard: [21, 22],
    exile: [],
    command: [],
  } as unknown as PlaySeatSnapshot
  const ctx: PlayZoneVerbContext = { seat, card: (id) => cards.get(id) }

  it('shuffles the graveyard in with move_cards then shuffle, in that order', () => {
    expect(zoneVerbFrames('graveyard_shuffle_into_library', ctx)).toEqual([
      { type: 'move_cards', cards: [21, 22], zone: 'library', placement: 'top', face_down: null },
      { type: 'shuffle' },
    ])
  })

  it('puts the graveyard on the bottom, or exiles it, in one frame', () => {
    expect(zoneVerbFrames('graveyard_to_library_bottom', ctx)).toEqual([
      {
        type: 'move_cards',
        cards: [21, 22],
        zone: 'library',
        placement: 'bottom',
        face_down: null,
      },
    ])
    expect(zoneVerbFrames('graveyard_to_exile', ctx)).toEqual([
      { type: 'move_cards', cards: [21, 22], zone: 'exile', placement: 'top', face_down: null },
    ])
  })

  it('redraws a hand with one redraw_hand, never a mulligan', () => {
    expect(zoneVerbFrames('hand_redraw', ctx)).toEqual([{ type: 'redraw_hand', n: null }])
  })

  it('wheels: discard the hand, then draw seven', () => {
    expect(zoneVerbFrames('hand_wheel', ctx)).toEqual([
      {
        type: 'move_cards',
        cards: [1, 2, 3],
        zone: 'graveyard',
        placement: 'top',
        face_down: null,
      },
      { type: 'draw', n: 7 },
    ])
  })

  it('discards or bottoms the hand in one frame', () => {
    expect(zoneVerbFrames('hand_to_graveyard', ctx)).toEqual([
      {
        type: 'move_cards',
        cards: [1, 2, 3],
        zone: 'graveyard',
        placement: 'top',
        face_down: null,
      },
    ])
    expect(zoneVerbFrames('hand_to_library_bottom', ctx)).toEqual([
      {
        type: 'move_cards',
        cards: [1, 2, 3],
        zone: 'library',
        placement: 'bottom',
        face_down: null,
      },
    ])
  })

  it('wraths everything I control, borrowed permanents included', () => {
    expect(zoneVerbFrames('permanents_to_graveyard', ctx)).toEqual([
      {
        type: 'move_cards',
        cards: [11, 12, 13, 14],
        zone: 'graveyard',
        placement: 'top',
        face_down: null,
      },
    ])
    expect(zoneVerbFrames('permanents_to_hand', ctx)).toEqual([
      {
        type: 'move_cards',
        cards: [11, 12, 13, 14],
        zone: 'hand',
        placement: null,
        face_down: null,
      },
    ])
  })

  it('removes only my tokens', () => {
    expect(zoneVerbCards('tokens_remove', ctx)).toEqual([12, 13])
    expect(zoneVerbFrames('tokens_remove', ctx)).toEqual([
      { type: 'move_cards', cards: [12, 13], zone: 'graveyard', placement: 'top', face_down: null },
    ])
  })

  it('sends nothing for an empty zone', () => {
    const empty: PlayZoneVerbContext = {
      seat: { ...seat, hand: [], graveyard: [], battlefield: [] },
      card: () => undefined,
    }
    for (const verb of PLAY_ZONE_VERBS) expect(zoneVerbFrames(verb.id, empty)).toEqual([])
  })

  it('chunks a battlefield swollen past the cap by tokens', () => {
    const many = range(1000, 450)
    const big: PlayZoneVerbContext = {
      seat: { ...seat, battlefield: many },
      card: (id) => token(id),
    }
    const frames = zoneVerbFrames('tokens_remove', big)
    expect(frames).toHaveLength(2)
    expect(frames.flatMap((f) => (f as { cards: number[] }).cards).sort()).toEqual(many.sort())
  })
})

describe('the selection menu', () => {
  it('offers the battlefield its state, counter and move verbs', () => {
    const ids = batchActionsFor('battlefield', [card(1), card(2)], 'commander').map((a) => a.id)
    expect(ids).toEqual([
      'tap',
      'plus_one',
      'minus_one',
      'counter_add',
      'to_hand',
      'to_library_top',
      'to_library_bottom',
      'to_graveyard',
      'to_exile',
      'to_exile_face_down',
      'to_command',
    ])
  })

  it('offers a counter only while every selected card can take it (the engine refuses all)', () => {
    const full = Object.fromEntries(range(1, MAX_CARD_COUNTERS).map((i) => [`kind ${i}`, 1]))
    const capped = card(1, { counters: full })
    const ids = (cards: PlayCardView[]) =>
      batchActionsFor('battlefield', cards, 'commander').map((a) => a.id)
    // One card at its cap of names, none of them +1/+1 or −1/−1: no new name for the batch.
    expect(ids([capped, card(2)])).not.toContain('plus_one')
    expect(ids([capped, card(2)])).not.toContain('minus_one')
    expect(ids([capped, card(2)])).not.toContain('counter_add')
    // Removing one it carries is still fine.
    expect(ids([capped, card(2)])).toContain('counter_remove')
    // A name the capped card already carries always moves.
    const withPlus = card(1, { counters: { ...full, 'kind 1': 0, '+1/+1': 2 } })
    expect(ids([withPlus, card(2)])).toContain('plus_one')
    expect(ids([withPlus, card(2)])).not.toContain('minus_one')
  })

  it('says untap when everything is tapped, and marks token-eating moves', () => {
    const actions = batchActionsFor(
      'battlefield',
      [card(1, { tapped: true }), { ...token(2), tapped: true }],
      'constructed',
    )
    expect(actions[0]?.id).toBe('untap')
    expect(actions.map((a) => a.id)).not.toContain('to_command')
    expect(actions.find((a) => a.id === 'to_graveyard')?.destructive).toBe(true)
  })

  it('offers a hand play and moves, but no hand-to-hand', () => {
    const ids = batchActionsFor('hand', [card(1, { zone: 'hand' })], 'commander').map((a) => a.id)
    expect(ids[0]).toBe('play')
    expect(ids).not.toContain('to_hand')
    expect(ids).not.toContain('tap')
  })

  it('maps every move entry onto a destination', () => {
    expect(batchMoveTarget('play')).toEqual({ zone: 'battlefield', placement: null })
    expect(batchMoveTarget('to_library_bottom')).toEqual({ zone: 'library', placement: 'bottom' })
    expect(batchMoveTarget('tap')).toBeNull()
  })
})

describe('confirmText', () => {
  it('words every verb in the singular for one card and the plural for more', () => {
    for (const verb of PLAY_ZONE_VERBS) {
      expect(confirmText(verb, 1)).not.toMatch(/\{|\b1 (cards|permanents|tokens)\b/)
      expect(confirmText(verb, 3)).toMatch(/\b3 (cards|permanents|tokens)\b/)
    }
    const discard = PLAY_ZONE_VERBS.find((v) => v.id === 'hand_to_graveyard')!
    expect(confirmText(discard, 1)).toBe('Put the 1 card in your hand into your graveyard.')
  })
})
