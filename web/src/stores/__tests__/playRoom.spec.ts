import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import type {
  PlayCardView,
  PlayPatch,
  PlayRoomSummary,
  PlaySeatSnapshot,
  PlaySnapshot,
} from '@/lib/api/play'
import type { SocketLike } from '@/lib/playSocket'
import { PLAY_ERROR_TTL_MS, RESYNC_RETRY_MS, usePlayRoomStore } from '@/stores/playRoom'

// The store is where "what the server said" becomes "what's on screen", and the failure modes
// are all silent ones: a dropped frame leaving the table one action behind forever, a token
// that left the battlefield still drawn, an opponent seated in the wrong chair. Each is pinned
// here against the patch stream the server actually sends.

class FakeSocket implements SocketLike {
  readyState = 1
  sent: string[] = []
  onopen: ((ev: unknown) => void) | null = null
  onmessage: ((ev: { data: unknown }) => void) | null = null
  onclose: ((ev: { code: number; reason: string }) => void) | null = null
  onerror: ((ev: unknown) => void) | null = null

  send(data: string): void {
    this.sent.push(data)
  }

  close(): void {
    this.readyState = 3
  }

  frames(): unknown[] {
    return this.sent.map((raw) => JSON.parse(raw))
  }
}

function seat(id: number, index: number, over: Partial<PlaySeatSnapshot> = {}): PlaySeatSnapshot {
  return {
    id,
    seat_index: index,
    name: `Seat ${index}`,
    is_host: index === 0,
    is_assistant: false,
    deck_name: 'A deck',
    life: 40,
    counters: {},
    commander_damage: {},
    out: false,
    flags: [],
    connected: true,
    library_count: 92,
    library_top: [],
    keeps_top_revealed: false,
    hand_count: 7,
    hand: null,
    battlefield: [],
    graveyard: [],
    exile: [],
    command: [],
    sideboard_count: 0,
    sideboard: [],
    ...over,
  }
}

function card(id: number, over: Partial<PlayCardView> = {}): PlayCardView {
  return {
    id,
    def: null,
    owner: 1,
    controller: 1,
    zone: 'battlefield',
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

const TURN = { number: 1, active_seat: 1, phase: 'main1' as const }

function snapshot(over: Partial<PlaySnapshot> = {}): PlaySnapshot {
  return {
    version: 5,
    status: 'playing',
    format: 'commander',
    starting_life: 40,
    viewer_seat: 2,
    seats: [seat(1, 0), seat(2, 1), seat(3, 2)],
    cards: [card(10), card(11)],
    turn: TURN,
    log: [],
    table: { monarch: null, initiative: null, day_night: null },
    winner: null,
    ...over,
  }
}

function patch(over: Partial<PlayPatch> = {}): PlayPatch {
  return {
    version: 6,
    status: 'playing',
    seats: [],
    cards: [],
    removed: [],
    turn: TURN,
    log: [],
    table: { monarch: null, initiative: null, day_night: null },
    winner: null,
    ...over,
  }
}

const ROOM: PlayRoomSummary = {
  id: 1,
  code: 'ABC234',
  game: 'mtg',
  label: 'Thursday pod',
  format: 'commander',
  starting_life: 40,
  max_players: 4,
  status: 'lobby',
  viewer_seat: null,
  seats: [],
  created_at: '2026-09-01T00:00:00Z',
  updated_at: '2026-09-01T00:00:00Z',
}

let socket: FakeSocket

/** A connected store with a hand-driven socket, so `resync` can be observed going out. */
function connectedStore() {
  const store = usePlayRoomStore()
  socket = new FakeSocket()
  store.useSocketFactory(() => socket)
  store.connect('mtg', 'ABC234', 'seat-token')
  return store
}

beforeEach(() => {
  setActivePinia(createPinia())
})

describe('lobby frames', () => {
  it('adopts the pushed room and the seat it says is ours', () => {
    const store = connectedStore()
    store.handleMessage({ type: 'lobby', room: ROOM, viewer_seat: 7 })

    expect(store.room?.code).toBe('ABC234')
    expect(store.mySeatId).toBe(7)
    expect(store.status).toBe('lobby')
    // No table until a snapshot arrives — the room page must keep showing the lobby.
    expect(store.hasTable).toBe(false)
  })

  it('reads is_host off the lobby seat before there is a table', () => {
    const store = connectedStore()
    store.handleMessage({
      type: 'lobby',
      room: {
        ...ROOM,
        seats: [
          {
            id: 7,
            seat_index: 0,
            display_name: 'Host',
            is_host: true,
            is_assistant: false,
            is_user: true,
            ready: false,
            connected: true,
            deck_source: null,
            deck_name: null,
            deck_card_count: null,
            commanders: [],
            sideboard_count: 0,
            companions: [],
          },
        ],
      },
      viewer_seat: 7,
    })
    expect(store.isHost).toBe(true)
  })
})

describe('snapshot then patches', () => {
  it('adopts a snapshot wholesale', () => {
    const store = connectedStore()
    store.handleMessage({ type: 'snapshot', snapshot: snapshot() })

    expect(store.hasTable).toBe(true)
    expect(store.version).toBe(5)
    expect(store.mySeatId).toBe(2)
    expect(store.seats).toHaveLength(3)
    expect(store.cards.size).toBe(2)
  })

  it('folds a consecutive patch in: changed seats, new cards, appended log', () => {
    const store = connectedStore()
    store.handleMessage({ type: 'snapshot', snapshot: snapshot() })

    store.handleMessage({
      type: 'patch',
      patch: patch({
        seats: [seat(2, 1, { life: 37 })],
        cards: [card(12, { tapped: true })],
        log: [
          {
            id: 1,
            seat: 2,
            kind: 'action',
            text: 'Seat 1 lost 3 life',
            at: '2026-09-01T00:00:00Z',
          },
        ],
      }),
    })

    expect(store.version).toBe(6)
    expect(store.seatById(2)?.life).toBe(37)
    // An untouched seat keeps its own row rather than being dropped by the partial list.
    expect(store.seatById(1)?.life).toBe(40)
    expect(store.card(12)?.tapped).toBe(true)
    expect(store.log).toHaveLength(1)
    expect(socket.frames()).not.toContainEqual({ type: 'resync' })
  })

  it('drops cards the patch removed', () => {
    const store = connectedStore()
    store.handleMessage({ type: 'snapshot', snapshot: snapshot() })

    // A token leaving the battlefield ceases to exist; leaving it drawn is the bug.
    store.handleMessage({ type: 'patch', patch: patch({ removed: [10] }) })

    expect(store.card(10)).toBeUndefined()
    expect(store.cards.size).toBe(1)
  })

  it('asks for a resync — and applies nothing — when a version is missed', () => {
    const store = connectedStore()
    store.handleMessage({ type: 'snapshot', snapshot: snapshot() })

    store.handleMessage({ type: 'patch', patch: patch({ version: 8, removed: [10] }) })

    expect(socket.frames()).toContainEqual({ type: 'resync' })
    // Guessing at the gap would show a table that never existed, so nothing moves.
    expect(store.version).toBe(5)
    expect(store.card(10)).toBeDefined()
  })

  it('asks once per gap, however many out-of-order patches arrive', () => {
    const store = connectedStore()
    store.handleMessage({ type: 'snapshot', snapshot: snapshot() })

    // A tab that was throttled in the background wakes to the whole burst it missed, and
    // every frame in it is out of order. One resync answers all of them; one *per patch* is
    // a flood the server answers with `too_fast` and then a 4008 close.
    for (const version of [8, 9, 10, 11]) {
      store.handleMessage({ type: 'patch', patch: patch({ version }) })
    }

    expect(socket.frames().filter((f) => JSON.stringify(f) === '{"type":"resync"}')).toHaveLength(1)
    expect(store.version).toBe(5)
  })

  it('asks again for the next gap once the snapshot has landed', () => {
    const store = connectedStore()
    store.handleMessage({ type: 'snapshot', snapshot: snapshot() })
    store.handleMessage({ type: 'patch', patch: patch({ version: 8 }) })
    // The snapshot is the answer, so the next gap is a new question — the latch must not
    // leave the table stuck one dropped frame behind forever.
    store.handleMessage({ type: 'snapshot', snapshot: snapshot({ version: 8 }) })

    store.handleMessage({ type: 'patch', patch: patch({ version: 12 }) })

    expect(socket.frames().filter((f) => JSON.stringify(f) === '{"type":"resync"}')).toHaveLength(2)
  })

  it('recovers from the gap when the fresh snapshot lands', () => {
    const store = connectedStore()
    store.handleMessage({ type: 'snapshot', snapshot: snapshot() })
    store.handleMessage({ type: 'patch', patch: patch({ version: 8 }) })

    store.handleMessage({
      type: 'snapshot',
      snapshot: snapshot({ version: 8, cards: [card(10)] }),
    })

    expect(store.version).toBe(8)
    expect(store.cards.size).toBe(1)
  })
})

describe('a resync the server throttles', () => {
  // The server answers a second resync inside its 2 s window with `error { too_fast }` (no
  // id: only actions carry one) and no snapshot. Left latched, every later patch would be
  // dropped in silence and the table would freeze; so the store asks again once, after the
  // window — never a storm, and never a "slow down" banner for a frame the player didn't send.
  const resyncs = () =>
    socket.frames().filter((f) => JSON.stringify(f) === '{"type":"resync"}').length

  afterEach(() => {
    vi.useRealTimers()
  })

  it('retries the refused resync once the window has passed, then recovers', () => {
    vi.useFakeTimers()
    const store = connectedStore()
    store.handleMessage({ type: 'snapshot', snapshot: snapshot() })
    store.handleMessage({ type: 'patch', patch: patch({ version: 8 }) })
    expect(resyncs()).toBe(1)

    store.handleMessage({ type: 'error', id: null, code: 'too_fast', message: 'slow down' })
    expect(store.lastError).toBeNull()
    // More of the burst arrives: still one question outstanding, nothing sent at once.
    store.handleMessage({ type: 'patch', patch: patch({ version: 9 }) })
    store.handleMessage({ type: 'error', id: null, code: 'too_fast', message: 'slow down' })
    expect(resyncs()).toBe(1)

    vi.advanceTimersByTime(RESYNC_RETRY_MS)
    expect(resyncs()).toBe(2)
    vi.advanceTimersByTime(RESYNC_RETRY_MS * 5)
    expect(resyncs()).toBe(2)

    store.handleMessage({ type: 'snapshot', snapshot: snapshot({ version: 9 }) })
    store.handleMessage({ type: 'patch', patch: patch({ version: 10, removed: [10] }) })
    expect(store.version).toBe(10)
    expect(store.card(10)).toBeUndefined()
  })

  it('drops the retry when the snapshot lands first, or the room is left', () => {
    vi.useFakeTimers()
    const store = connectedStore()
    store.handleMessage({ type: 'snapshot', snapshot: snapshot() })
    store.handleMessage({ type: 'patch', patch: patch({ version: 8 }) })
    store.handleMessage({ type: 'error', id: null, code: 'too_fast', message: 'slow down' })
    store.handleMessage({ type: 'snapshot', snapshot: snapshot({ version: 8 }) })
    vi.advanceTimersByTime(RESYNC_RETRY_MS * 2)
    expect(resyncs()).toBe(1)

    store.handleMessage({ type: 'patch', patch: patch({ version: 12 }) })
    store.handleMessage({ type: 'error', id: null, code: 'too_fast', message: 'slow down' })
    expect(resyncs()).toBe(2)
    store.reset()
    vi.advanceTimersByTime(RESYNC_RETRY_MS * 2)
    expect(resyncs()).toBe(2)
  })

  it('still shows an action’s own too_fast', () => {
    const store = connectedStore()
    store.handleMessage({ type: 'snapshot', snapshot: snapshot() })
    store.handleMessage({ type: 'patch', patch: patch({ version: 8 }) })
    store.handleMessage({ type: 'error', id: 3, code: 'too_fast', message: 'slow down' })
    expect(store.lastError?.code).toBe('too_fast')
  })
})

describe('reading the table', () => {
  it('lists a zone in its stored order and skips cards it cannot see', () => {
    const store = connectedStore()
    store.handleMessage({
      type: 'snapshot',
      snapshot: snapshot({
        seats: [seat(1, 0, { battlefield: [11, 10], graveyard: [99] }), seat(2, 1)],
        cards: [card(10), card(11)],
      }),
    })

    expect(store.cardsIn(1, 'battlefield').map((c) => c.id)).toEqual([11, 10])
    // 99 is in the seat's graveyard list but not in our card map — a hidden card is skipped,
    // never rendered as a blank.
    expect(store.cardsIn(1, 'graveyard')).toEqual([])
    // A library is a count, never a list of ids: asking for one must not leak an order.
    expect(store.cardsIn(1, 'library')).toEqual([])
  })

  it('keeps my sideboard in step with patched seats, and drops a card gone into theirs', () => {
    const store = connectedStore()
    store.handleMessage({
      type: 'snapshot',
      snapshot: snapshot({
        seats: [
          seat(1, 0, { graveyard: [12], sideboard_count: 4 }),
          seat(2, 1, { hand: [], sideboard: [20, 21], sideboard_count: 2 }),
          seat(3, 2),
        ],
        cards: [
          card(12, { zone: 'graveyard' }),
          card(20, { owner: 2, controller: 2, zone: 'sideboard' }),
          card(21, { owner: 2, controller: 2, zone: 'sideboard' }),
        ],
      }),
    })
    expect(store.cardsIn(2, 'sideboard').map((c) => c.id)).toEqual([20, 21])
    // Another seat's sideboard has no ids to list, whatever its count says.
    expect(store.cardsIn(1, 'sideboard')).toEqual([])

    // 20 to my hand: my seat comes back with the shorter sideboard, the card in its new zone.
    store.handleMessage({
      type: 'patch',
      patch: patch({
        seats: [seat(2, 1, { hand: [20], sideboard: [21], sideboard_count: 1 })],
        cards: [card(20, { owner: 2, controller: 2, zone: 'hand' })],
      }),
    })
    expect(store.cardsIn(2, 'sideboard').map((c) => c.id)).toEqual([21])
    expect(store.cardsIn(2, 'hand').map((c) => c.id)).toEqual([20])
    expect(store.mySeat?.sideboard_count).toBe(1)

    // Seat 1 puts its graveyard card into its sideboard: I am told it is `removed`.
    store.handleMessage({
      type: 'patch',
      patch: patch({
        version: 7,
        seats: [seat(1, 0, { graveyard: [], sideboard_count: 5 })],
        removed: [12],
      }),
    })
    expect(store.card(12)).toBeUndefined()
    expect(store.seatById(1)?.sideboard_count).toBe(5)
    expect(store.cardsIn(1, 'graveyard')).toEqual([])
  })

  it('orders opponents clockwise from my seat', () => {
    const store = connectedStore()
    store.handleMessage({ type: 'snapshot', snapshot: snapshot({ viewer_seat: 2 }) })

    // Seats are [1, 2, 3] and mine is 2, so the table reads 3 then 1 — the order you'd see
    // going round from your own chair, which is what the board layout draws.
    expect(store.opponents.map((s) => s.id)).toEqual([3, 1])
    expect(store.isMyTurn).toBe(false)
  })

  it('gives a spectator every seat, in table order', () => {
    const store = connectedStore()
    store.handleMessage({ type: 'snapshot', snapshot: snapshot({ viewer_seat: null }) })

    expect(store.mySeatId).toBeNull()
    expect(store.opponents.map((s) => s.id)).toEqual([1, 2, 3])
  })
})

describe('errors, peeks and teardown', () => {
  it('keeps the last error until it is cleared, and the last peek until the UI clears it', () => {
    const store = connectedStore()
    store.handleMessage({ type: 'error', id: 4, code: 'not_your_card', message: 'Not yours' })
    expect(store.lastError).toEqual({
      id: 4,
      code: 'not_your_card',
      message: 'Not yours',
      seq: 1,
    })
    store.clearError()
    expect(store.lastError).toBeNull()

    store.handleMessage({
      type: 'peek',
      peek: { kind: 'look_top', cards: [] },
    })
    expect(store.peek).not.toBeNull()
    store.clearPeek()
    expect(store.peek).toBeNull()
  })

  it('remembers why the server closed us', () => {
    const store = connectedStore()
    store.handleMessage({ type: 'closed', reason: 'the host closed this room' })
    expect(store.closedReason).toBe('the host closed this room')
  })

  it('keeps the close code beside the reason, and lets a recovery clear both', () => {
    const store = connectedStore()
    // The reason is prose for the player; only the code says whether this is recoverable.
    socket.onclose?.({ code: 4003, reason: 'that seat token is not for this room' })

    expect(store.closedCode).toBe(4003)
    expect(store.closedReason).toBe('that seat token is not for this room')

    store.clearClosed()
    expect(store.closedCode).toBeNull()
    expect(store.closedReason).toBeNull()
  })

  it('reset drops the table so the next room starts clean', () => {
    const store = connectedStore()
    store.handleMessage({ type: 'snapshot', snapshot: snapshot() })

    store.reset()

    expect(store.hasTable).toBe(false)
    expect(store.seats).toEqual([])
    expect(store.cards.size).toBe(0)
    expect(store.mySeatId).toBeNull()
    expect(store.connection).toBe('idle')
  })
})

describe('a face-down card in exile, through a whole sequence', () => {
  // Ana (seat 1) foretells a card from her unrevealed hand, lets Bo (seat 2) look at it, Bo
  // turns it face up, and Ana puts it back in her hand. Cy (seat 3) and a spectator watch.
  //
  // Each viewer gets its own stream, exactly as `view::patch_for` builds it: the def reaches
  // only the `visible_to` seat, everyone else gets the scrubbed id (def null, x/y 0, no
  // counters), and the foretell re-mints the card — the exiled card is a new id 77, and the
  // hand id 10 is `removed` for Ana alone (nobody else ever held it; telling them would link
  // it to the face-down card). The bug this pins is a single-action test passing while the *next*
  // frame (a let_look, a turn up) finds nothing to update.
  const BOLT = {
    card_id: 'bolt',
    game: 'mtg',
    name: 'Lightning Bolt',
    faces: [
      {
        name: 'Lightning Bolt',
        mana_cost: '{R}',
        type_line: 'Instant',
        oracle_text: null,
        power: null,
        toughness: null,
        loyalty: null,
      },
    ],
    back_image: false,
    has_image: true,
    colors: ['R'],
    cmc: 1,
    is_commander: false,
    is_token: false,
    is_companion: false,
    is_sideboard: false,
  }
  type Viewer = 1 | 2 | 3 | null

  /** The exiled card as `viewer` sees it while `visibleTo` may look. */
  function exiled(viewer: Viewer, visibleTo: number | null): PlayCardView {
    const looks = viewer !== null && viewer === visibleTo
    return card(77, {
      zone: 'exile',
      face_down: true,
      visible_to: visibleTo,
      def: looks ? BOLT : null,
    })
  }

  function stream(viewer: Viewer): { type: 'snapshot' | 'patch'; body: unknown }[] {
    const anaHand = viewer === 1 ? [10] : null
    const anaHandCards = viewer === 1 ? [card(10, { zone: 'hand', def: BOLT })] : []
    return [
      {
        type: 'snapshot',
        body: snapshot({
          viewer_seat: viewer,
          seats: [seat(1, 0, { hand: anaHand, hand_count: 1 }), seat(2, 1), seat(3, 2)],
          cards: anaHandCards,
        }),
      },
      // v6: Ana exiles it face down → re-minted as 77, only Ana may look.
      {
        type: 'patch',
        body: patch({
          version: 6,
          seats: [seat(1, 0, { hand: viewer === 1 ? [] : null, hand_count: 0, exile: [77] })],
          cards: [exiled(viewer, 1)],
          removed: viewer === 1 ? [10] : [],
        }),
      },
      // v7: Ana lets Bo look — Ana's copy loses its def, Bo's gains it.
      { type: 'patch', body: patch({ version: 7, cards: [exiled(viewer, 2)] }) },
      // v8: Bo turns it face up — public now.
      {
        type: 'patch',
        body: patch({
          version: 8,
          cards: [card(77, { zone: 'exile', def: BOLT, face_down: false, visible_to: null })],
        }),
      },
      // v9: back to Ana's hand — Ana keeps the id, everyone else is told it left.
      viewer === 1
        ? {
            type: 'patch',
            body: patch({
              version: 9,
              seats: [seat(1, 0, { hand: [77], hand_count: 1, exile: [] })],
              cards: [card(77, { zone: 'hand', def: BOLT })],
            }),
          }
        : {
            type: 'patch',
            body: patch({
              version: 9,
              seats: [seat(1, 0, { hand: null, hand_count: 1, exile: [] })],
              removed: [77],
            }),
          },
    ]
  }

  function play(viewer: Viewer, frames: number) {
    const store = connectedStore()
    for (const frame of stream(viewer).slice(0, frames)) {
      if (frame.type === 'snapshot') {
        store.handleMessage({ type: 'snapshot', snapshot: frame.body as PlaySnapshot })
      } else {
        store.handleMessage({ type: 'patch', patch: frame.body as PlayPatch })
      }
    }
    expect(socket.frames()).not.toContainEqual({ type: 'resync' })
    return store
  }

  it('re-keys the foretold card: the hand id is gone, the exiled one is new', () => {
    for (const viewer of [1, 2, 3, null] as Viewer[]) {
      const store = play(viewer, 2)
      expect(store.card(10)).toBeUndefined()
      expect(store.cardsIn(1, 'exile').map((c) => c.id)).toEqual([77])
      expect(store.cardsIn(1, 'hand')).toEqual([])
    }
  })

  it('shows the def only to the looker after the foretell', () => {
    expect(play(1, 2).card(77)?.def?.name).toBe('Lightning Bolt')
    expect(play(2, 2).card(77)?.def).toBeNull()
    expect(play(3, 2).card(77)?.def).toBeNull()
    expect(play(null, 2).card(77)?.def).toBeNull()
    // Who may look is public to everyone.
    expect(play(null, 2).card(77)?.visible_to).toBe(1)
  })

  it('hands the def over on let_look — the old looker keeps the card, without its def', () => {
    const ana = play(1, 3)
    expect(ana.card(77)).toMatchObject({ def: null, face_down: true, visible_to: 2 })
    expect(ana.cardsIn(1, 'exile')).toHaveLength(1)
    expect(play(2, 3).card(77)?.def?.name).toBe('Lightning Bolt')
    expect(play(3, 3).card(77)?.def).toBeNull()
    expect(play(null, 3).card(77)?.def).toBeNull()
  })

  it('makes it public for everyone once turned face up', () => {
    for (const viewer of [1, 2, 3, null] as Viewer[]) {
      expect(play(viewer, 4).card(77)).toMatchObject({
        face_down: false,
        visible_to: null,
        def: { name: 'Lightning Bolt' },
      })
    }
  })

  it('re-keys a face-down card going back to the hand: only its owner learns the new id', () => {
    // v7 instead: Ana puts the still face-down 77 back in her hand. The server re-mints it
    // (88): everyone held 77, so everyone gets it in `removed`; 88 reaches Ana alone, in
    // `cards`, and is never in anyone's `removed`.
    function returned(viewer: Viewer) {
      const store = play(viewer, 2)
      store.handleMessage({
        type: 'patch',
        patch: patch({
          version: 7,
          seats: [seat(1, 0, { hand: viewer === 1 ? [88] : null, hand_count: 1, exile: [] })],
          cards: viewer === 1 ? [card(88, { zone: 'hand', def: BOLT })] : [],
          removed: [77],
        }),
      })
      expect(socket.frames()).not.toContainEqual({ type: 'resync' })
      expect(store.version).toBe(7)
      expect(store.card(77)).toBeUndefined()
      expect(store.cardsIn(1, 'exile')).toEqual([])
      return store
    }

    const ana = returned(1)
    expect(ana.cardsIn(1, 'hand').map((c) => c.id)).toEqual([88])
    expect(ana.card(88)).toMatchObject({
      zone: 'hand',
      face_down: false,
      visible_to: null,
      def: { name: 'Lightning Bolt' },
    })
    for (const viewer of [2, 3, null] as Viewer[]) {
      const store = returned(viewer)
      expect(store.card(88)).toBeUndefined()
      expect(store.cardsIn(1, 'hand')).toEqual([])
    }
  })

  it('takes it off every other table when it goes back to the hand', () => {
    expect(
      play(1, 5)
        .cardsIn(1, 'hand')
        .map((c) => c.id),
    ).toEqual([77])
    for (const viewer of [2, 3, null] as Viewer[]) {
      const store = play(viewer, 5)
      expect(store.card(77)).toBeUndefined()
      expect(store.cardsIn(1, 'exile')).toEqual([])
      expect(store.version).toBe(9)
    }
  })
})

describe('counters, trackers and designations across a patch stream', () => {
  const NONE = { monarch: null, initiative: null, day_night: null }

  it('keeps the table state from the snapshot and replaces it from every patch', () => {
    const store = connectedStore()
    store.handleMessage({
      type: 'snapshot',
      snapshot: snapshot({ table: { ...NONE, day_night: 'day' } }),
    })
    expect(store.table).toEqual({ monarch: null, initiative: null, day_night: 'day' })

    // Seat 2 becomes the monarch …
    store.handleMessage({
      type: 'patch',
      patch: patch({ version: 6, table: { monarch: 2, initiative: null, day_night: 'day' } }),
    })
    expect(store.table.monarch).toBe(2)

    // … seat 3 takes it (and night falls) …
    store.handleMessage({
      type: 'patch',
      patch: patch({ version: 7, table: { monarch: 3, initiative: 2, day_night: 'night' } }),
    })
    expect(store.table).toEqual({ monarch: 3, initiative: 2, day_night: 'night' })

    // … and the holder concedes: the patch carries the seat out and the crown unclaimed.
    store.handleMessage({
      type: 'patch',
      patch: patch({
        version: 8,
        seats: [seat(3, 2, { out: true, flags: ['citys_blessing'] })],
        table: { monarch: null, initiative: 2, day_night: 'night' },
      }),
    })
    expect(store.table.monarch).toBeNull()
    expect(store.table.initiative).toBe(2)
    expect(store.seatById(3)?.out).toBe(true)
    // A conceded seat keeps its flags.
    expect(store.seatById(3)?.flags).toEqual(['citys_blessing'])
    expect(store.version).toBe(8)

    // A patch that changes nothing about the table still carries it whole.
    store.handleMessage({
      type: 'patch',
      patch: patch({ version: 9, table: { monarch: null, initiative: 2, day_night: 'night' } }),
    })
    expect(store.table).toEqual({ monarch: null, initiative: 2, day_night: 'night' })
  })

  it('follows a counter on an exile card up, down to gone, and off with the card', () => {
    const store = connectedStore()
    store.handleMessage({
      type: 'snapshot',
      snapshot: snapshot({
        seats: [seat(1, 0), seat(2, 1, { exile: [20] }), seat(3, 2)],
        cards: [card(20, { owner: 2, controller: 2, zone: 'exile' })],
      }),
    })

    store.handleMessage({
      type: 'patch',
      patch: patch({
        version: 6,
        cards: [card(20, { owner: 2, controller: 2, zone: 'exile', counters: { time: 2 } })],
      }),
    })
    expect(store.card(20)?.counters).toEqual({ time: 2 })

    store.handleMessage({
      type: 'patch',
      patch: patch({
        version: 7,
        cards: [card(20, { owner: 2, controller: 2, zone: 'exile', counters: { time: 1 } })],
      }),
    })
    store.handleMessage({
      type: 'patch',
      patch: patch({
        version: 8,
        cards: [card(20, { owner: 2, controller: 2, zone: 'exile', counters: {} })],
      }),
    })
    expect(store.card(20)?.counters).toEqual({})
    expect(store.cardsIn(2, 'exile').map((c) => c.id)).toEqual([20])

    // Cast from exile: the card arrives on the battlefield (counters cleared by the move).
    store.handleMessage({
      type: 'patch',
      patch: patch({
        version: 9,
        seats: [seat(2, 1, { exile: [], battlefield: [20] })],
        cards: [card(20, { owner: 2, controller: 2, zone: 'battlefield' })],
      }),
    })
    expect(store.cardsIn(2, 'exile')).toEqual([])
    expect(store.cardsIn(2, 'battlefield').map((c) => c.zone)).toEqual(['battlefield'])
    expect(store.card(20)?.counters).toEqual({})
  })

  it('keeps a commander’s recorded casts through a zone change and a player counter set', () => {
    const store = connectedStore()
    store.handleMessage({
      type: 'snapshot',
      snapshot: snapshot({
        seats: [seat(1, 0), seat(2, 1, { command: [30] }), seat(3, 2)],
        cards: [card(30, { owner: 2, controller: 2, zone: 'command', commander_casts: 1 })],
      }),
    })
    store.handleMessage({
      type: 'patch',
      patch: patch({
        version: 6,
        seats: [seat(2, 1, { command: [], battlefield: [30] })],
        cards: [card(30, { owner: 2, controller: 2, zone: 'battlefield', commander_casts: 2 })],
      }),
    })
    store.handleMessage({
      type: 'patch',
      patch: patch({
        version: 7,
        seats: [seat(2, 1, { battlefield: [30], counters: { poison: 2, 'the ring': 1 } })],
      }),
    })
    expect(store.card(30)?.commander_casts).toBe(2)
    expect(store.seatById(2)?.counters).toEqual({ poison: 2, 'the ring': 1 })
  })

  it('reset forgets the table state', () => {
    const store = connectedStore()
    store.handleMessage({
      type: 'snapshot',
      snapshot: snapshot({ table: { monarch: 1, initiative: 1, day_night: 'night' } }),
    })
    store.reset()
    expect(store.table).toEqual(NONE)
  })
})

describe("a refusal clears itself on the store's own clock", () => {
  // The timer used to live in `PlayLog`, which on a phone sits in a closed sheet: a refusal
  // made there never cleared, and turned up — stale — whenever the log was next opened.
  beforeEach(() => {
    vi.useFakeTimers()
  })

  afterEach(() => {
    vi.useRealTimers()
  })

  it('clears after the TTL with nothing mounted to clear it', () => {
    const store = connectedStore()
    store.handleMessage({ type: 'error', id: 1, code: 'seat_out', message: 'You are out' })
    expect(store.lastError?.message).toBe('You are out')

    vi.advanceTimersByTime(PLAY_ERROR_TTL_MS - 1)
    expect(store.lastError).not.toBeNull()
    vi.advanceTimersByTime(1)
    expect(store.lastError).toBeNull()
  })

  it('restarts the clock for each refusal, and tells two identical ones apart', () => {
    const store = connectedStore()
    const frame = { type: 'error', id: 7, code: 'invalid', message: 'No' } as const
    store.handleMessage(frame)
    const first = store.lastError?.seq
    vi.advanceTimersByTime(PLAY_ERROR_TTL_MS - 100)

    // The same words again are a second thing that went wrong, not the first one lingering:
    // a new `seq` (which the banner keys on) and a full TTL from now.
    store.handleMessage(frame)
    expect(store.lastError?.seq).toBe((first ?? 0) + 1)
    vi.advanceTimersByTime(PLAY_ERROR_TTL_MS - 1)
    expect(store.lastError).not.toBeNull()
    vi.advanceTimersByTime(1)
    expect(store.lastError).toBeNull()
  })

  it('drops a refusal, and its timer, when the connection goes', () => {
    const store = connectedStore()
    store.handleMessage({ type: 'error', id: 2, code: 'invalid', message: 'No' })
    store.disconnect()
    expect(store.lastError).toBeNull()

    // A later refusal gets its own full TTL; the old timer can't cut it short.
    store.handleMessage({ type: 'error', id: 3, code: 'invalid', message: 'Again' })
    vi.advanceTimersByTime(PLAY_ERROR_TTL_MS - 1)
    expect(store.lastError?.message).toBe('Again')
  })
})
