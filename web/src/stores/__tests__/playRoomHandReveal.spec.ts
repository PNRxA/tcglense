import { beforeEach, describe, expect, it } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import type {
  PlayCardDef,
  PlayCardView,
  PlayPatch,
  PlaySeatSnapshot,
  PlaySnapshot,
} from '@/lib/api/play'
import { handVisibility, visibleHandCards } from '@/lib/playTableHand'
import { usePlayRoomStore } from '@/stores/playRoom'

// Another seat's revealed (or privately shown) hand cards, as the store folds the stream.
//
// Mocking a single `send` proves nothing here: what matters is that the *sequence* of frames
// the server sends a viewer — the reveal, a draw that must not widen the view, a revealed card
// leaving for the battlefield (still visible, no longer in hand) or for the library
// (`removed`), and the hide — leaves the derived "hand cards of seat X I can see" right after
// every step. Each frame below is the one the server sends to *that* viewer.

const OWNER = 1
const VIEWER = 2
const OTHER = 3
const TURN = { number: 2, active_seat: OWNER, phase: 'main1' as const }

function def(name: string): PlayCardDef {
  return {
    card_id: `id-${name}`,
    game: 'mtg',
    name,
    faces: [
      {
        name,
        mana_cost: null,
        type_line: 'Instant',
        oracle_text: null,
        power: null,
        toughness: null,
        loyalty: null,
      },
    ],
    back_image: false,
    has_image: true,
    colors: [],
    cmc: 1,
    is_commander: false,
    is_token: false,
    is_companion: false,
    is_sideboard: false,
  }
}

function card(id: number, over: Partial<PlayCardView> = {}): PlayCardView {
  return {
    id,
    def: def(`Card ${id}`),
    owner: OWNER,
    controller: OWNER,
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
    ...over,
  }
}

function seat(id: number, over: Partial<PlaySeatSnapshot> = {}): PlaySeatSnapshot {
  return {
    id,
    seat_index: id - 1,
    name: `Seat ${id}`,
    is_host: id === OWNER,
    is_assistant: false,
    deck_name: null,
    life: 40,
    counters: {},
    commander_damage: {},
    flags: [],
    out: false,
    connected: true,
    library_count: 90,
    hand_count: 7,
    hand: [],
    battlefield: [],
    graveyard: [],
    exile: [],
    command: [],
    library_top: [],
    keeps_top_revealed: false,
    sideboard_count: 0,
    sideboard: [],
    ...over,
  }
}

/** The owner's seat as a non-owner sees it: counts, plus the visible hand ids. */
function owner(hand: number[], over: Partial<PlaySeatSnapshot> = {}): PlaySeatSnapshot {
  return seat(OWNER, { hand_count: 4, hand, ...over })
}

function snapshot(viewer: number | null): PlaySnapshot {
  return {
    version: 1,
    status: 'playing',
    format: 'commander',
    starting_life: 40,
    viewer_seat: viewer,
    seats: [owner([]), seat(VIEWER, { hand: [], hand_count: 0 }), seat(OTHER)],
    cards: [],
    table: { monarch: null, initiative: null, day_night: null },
    turn: TURN,
    log: [],
    winner: null,
  }
}

function patch(version: number, over: Partial<PlayPatch>): PlayPatch {
  return {
    version,
    status: 'playing',
    seats: [],
    cards: [],
    removed: [],
    table: { monarch: null, initiative: null, day_night: null },
    turn: TURN,
    log: [],
    winner: null,
    ...over,
  }
}

function setup(viewer: number | null) {
  const store = usePlayRoomStore()
  store.handleMessage({ type: 'snapshot', snapshot: snapshot(viewer) })
  const apply = (p: PlayPatch) => store.handleMessage({ type: 'patch', patch: p })
  /** The derived view under test: which of the owner's hand cards this viewer can see, and why. */
  const visible = () =>
    visibleHandCards(store.seatById(OWNER)!, (id) => store.card(id)).map(
      (c) => `${c.id}:${handVisibility(c, store.mySeatId)}`,
    )
  return { store, apply, visible }
}

/**
 * The public reveal → draw → play one → bin one → hide sequence. Every non-owner receives the
 * same frames for a public reveal, so the same script runs for an opponent and a spectator.
 */
function publicRevealSequence(viewer: number | null) {
  const { store, apply, visible } = setup(viewer)
  expect(visible()).toEqual([])

  // v2: reveal_hand — the four cards arrive revealed, and the seat lists them.
  apply(
    patch(2, {
      seats: [owner([1, 2, 3, 4])],
      cards: [1, 2, 3, 4].map((id) => card(id, { revealed: true })),
    }),
  )
  expect(visible()).toEqual(['1:revealed', '2:revealed', '3:revealed', '4:revealed'])

  // v3: they draw — the count grows, the visible list does not (a drawn card isn't revealed).
  apply(patch(3, { seats: [owner([1, 2, 3, 4], { hand_count: 5, library_count: 89 })] }))
  expect(store.seatById(OWNER)?.hand_count).toBe(5)
  expect(visible()).toEqual(['1:revealed', '2:revealed', '3:revealed', '4:revealed'])

  // v4: a revealed card is played — it stays on the table, just not in their hand.
  apply(
    patch(4, {
      seats: [owner([1, 3, 4], { hand_count: 4, library_count: 89, battlefield: [2] })],
      cards: [card(2, { zone: 'battlefield', x: 0.5, y: 0.5 })],
    }),
  )
  expect(visible()).toEqual(['1:revealed', '3:revealed', '4:revealed'])
  expect(store.cardsIn(OWNER, 'battlefield').map((c) => c.id)).toEqual([2])

  // v5: another goes to the top of their library — hidden again, so it is `removed`.
  apply(
    patch(5, {
      seats: [owner([1, 4], { hand_count: 3, library_count: 90, battlefield: [2] })],
      removed: [3],
    }),
  )
  expect(store.card(3)).toBeUndefined()
  expect(visible()).toEqual(['1:revealed', '4:revealed'])

  // v6: hide hand — the rest are removed, nothing is left to draw.
  apply(
    patch(6, {
      seats: [owner([], { hand_count: 3, library_count: 90, battlefield: [2] })],
      removed: [1, 4],
    }),
  )
  expect(visible()).toEqual([])
  expect(store.seatById(OWNER)?.hand_count).toBe(3)
  return store
}

describe('another seat revealing its hand, folded patch by patch', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
  })

  it('follows reveal → draw → play → to library → hide for an opponent', () => {
    expect(publicRevealSequence(VIEWER).version).toBe(6)
  })

  it('follows the same sequence for a spectator', () => {
    expect(publicRevealSequence(null).version).toBe(6)
  })

  it('shows a privately shown card to its one viewer, until it is taken back', () => {
    const { apply, visible } = setup(VIEWER)
    // v2: show_hand to me, one card — it arrives with `shown_to: [me]`, not revealed.
    apply(patch(2, { seats: [owner([3])], cards: [card(3, { shown_to: [VIEWER] })] }))
    expect(visible()).toEqual(['3:shown'])

    // v3: they reveal another to the whole table — both runs, each for its own reason.
    apply(patch(3, { seats: [owner([1, 3])], cards: [card(1, { revealed: true })] }))
    expect(visible()).toEqual(['1:revealed', '3:shown'])

    // v4: they stop showing me card 3 — `removed`, and the list shrinks.
    apply(patch(4, { seats: [owner([1])], removed: [3] }))
    expect(visible()).toEqual(['1:revealed'])
  })

  it('drops a shown card that leaves the hand for a hidden zone', () => {
    const { apply, visible } = setup(VIEWER)
    apply(patch(2, { seats: [owner([3])], cards: [card(3, { shown_to: [VIEWER] })] }))
    expect(visible()).toEqual(['3:shown'])
    apply(patch(3, { seats: [owner([], { hand_count: 3, library_count: 91 })], removed: [3] }))
    expect(visible()).toEqual([])
  })

  it('never shows a spectator or a third seat a card shown to someone else', () => {
    // What those viewers receive for a private show: the seat (its count unchanged) and no card.
    for (const viewer of [null, OTHER]) {
      setActivePinia(createPinia())
      const { apply, visible } = setup(viewer)
      apply(patch(2, { seats: [owner([])] }))
      expect(visible()).toEqual([])
    }
  })
})
