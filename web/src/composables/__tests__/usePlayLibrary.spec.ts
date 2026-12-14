import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { defineComponent, h, nextTick } from 'vue'
import { mount } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'
import { usePlayTable, type PlayTableApi } from '@/composables/usePlayTable'
import { usePlayRoomStore } from '@/stores/playRoom'
import type { PlayCardView, PlayPatch, PlaySeatSnapshot, PlaySnapshot } from '@/lib/api/play'

// The library verbs: everything a card asks of a library that the player must be able to do
// without seeing a hidden card. Each verb's exact payload is pinned (the engine refuses a
// shape it doesn't know, wholesale), and so is the one flow the store makes possible — a
// revealed top that comes and goes in patches.

const ME = 1
const BO = 2

function seat(overrides: Partial<PlaySeatSnapshot> & { id: number }): PlaySeatSnapshot {
  return {
    seat_index: 0,
    name: 'Ana',
    is_host: true,
    is_assistant: false,
    deck_name: null,
    life: 40,
    counters: {},
    commander_damage: {},
    out: false,
    flags: [],
    connected: true,
    library_count: 90,
    library_top: [],
    keeps_top_revealed: false,
    hand_count: 1,
    hand: [101],
    battlefield: [111],
    graveyard: [],
    exile: [],
    command: [],
    sideboard_count: 0,
    sideboard: [],
    ...overrides,
  }
}

function card(id: number, zone: PlayCardView['zone'], owner = ME): PlayCardView {
  return {
    id,
    def: {
      card_id: `c${id}`,
      game: 'mtg',
      name: `Card ${id}`,
      faces: [
        {
          name: `Card ${id}`,
          mana_cost: null,
          type_line: null,
          oracle_text: null,
          power: null,
          toughness: null,
          loyalty: null,
        },
      ],
      back_image: false,
      has_image: true,
      colors: [],
      cmc: null,
      is_commander: false,
      is_token: false,
      is_companion: false,
      is_sideboard: false,
    },
    owner,
    controller: owner,
    zone,
    tapped: false,
    face_down: false,
    face_index: 0,
    revealed: zone === 'library',
    shown_to: [],
    counters: {},
    commander_casts: 0,
    x: 0.5,
    y: 0.5,
    attached_to: null,
    power_toughness: null,
    visible_to: null,
  }
}

function snapshot(overrides: Partial<PlaySnapshot> = {}): PlaySnapshot {
  return {
    version: 1,
    status: 'playing',
    format: 'commander',
    starting_life: 40,
    viewer_seat: ME,
    seats: [
      seat({ id: ME }),
      seat({ id: BO, seat_index: 1, name: 'Bo', hand: null, battlefield: [] }),
    ],
    cards: [card(101, 'hand'), card(111, 'battlefield')],
    turn: { number: 1, active_seat: ME, phase: 'main1' },
    table: { monarch: null, initiative: null, day_night: null },
    log: [],
    winner: null,
    ...overrides,
  }
}

function patch(version: number, over: Partial<PlayPatch> = {}): PlayPatch {
  return {
    version,
    status: 'playing',
    seats: [],
    cards: [],
    removed: [],
    turn: { number: 1, active_seat: ME, phase: 'main1' },
    table: { monarch: null, initiative: null, day_night: null },
    log: [],
    winner: null,
    ...over,
  }
}

const mounted: { unmount: () => void }[] = []

function makeTable(state: PlaySnapshot = snapshot()) {
  const store = usePlayRoomStore()
  store.game = 'mtg'
  store.handleMessage({ type: 'snapshot', snapshot: state })
  const send = vi.spyOn(store, 'send').mockReturnValue(1)
  let api!: PlayTableApi
  const wrapper = mount(
    defineComponent({
      setup() {
        api = usePlayTable()
        return () => h('div')
      },
    }),
  )
  mounted.push(wrapper)
  return { api, store, send }
}

/** Answer the next `window.prompt` with `answer` (null = the player cancelled). */
function answer(value: string | null) {
  return vi.spyOn(window, 'prompt').mockReturnValueOnce(value)
}

describe('usePlayLibrary, moving cards without looking', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
  })

  afterEach(() => {
    while (mounted.length) mounted.pop()?.unmount()
    vi.restoreAllMocks()
  })

  it('mills the count asked for, from the top, into the graveyard', () => {
    const { api, send } = makeTable()
    answer('3')
    api.mill()
    expect(send).toHaveBeenLastCalledWith({
      type: 'move_from_library',
      n: 3,
      zone: 'graveyard',
      from: 'top',
      face_down: false,
    })
  })

  it('exiles from the top, face up', () => {
    const { api, send } = makeTable()
    answer('2')
    api.exileTop()
    expect(send).toHaveBeenLastCalledWith({
      type: 'move_from_library',
      n: 2,
      zone: 'exile',
      from: 'top',
      face_down: false,
    })
  })

  it('exiles the top card face down without looking — nobody, me included, may look', () => {
    const { api, send } = makeTable()
    const prompt = vi.spyOn(window, 'prompt')
    api.exileTopFaceDown()
    // One card, no count prompt: the server lands it with `visible_to: null`.
    expect(prompt).not.toHaveBeenCalled()
    expect(send).toHaveBeenLastCalledWith({
      type: 'move_from_library',
      n: 1,
      zone: 'exile',
      from: 'top',
      face_down: true,
    })
  })

  it('plays the top card face down for a manifest or a cloak, with no prompt', () => {
    const { api, send } = makeTable()
    const prompt = vi.spyOn(window, 'prompt')
    api.playTopFaceDown()
    expect(prompt).not.toHaveBeenCalled()
    expect(send).toHaveBeenLastCalledWith({
      type: 'move_from_library',
      n: 1,
      zone: 'battlefield',
      from: 'top',
      face_down: true,
    })
  })

  it('takes the bottom card to the graveyard or to hand', () => {
    const { api, send } = makeTable()
    api.bottomToGraveyard()
    expect(send).toHaveBeenLastCalledWith({
      type: 'move_from_library',
      n: 1,
      zone: 'graveyard',
      from: 'bottom',
      face_down: false,
    })
    api.drawFromBottom()
    expect(send).toHaveBeenLastCalledWith({
      type: 'move_from_library',
      n: 1,
      zone: 'hand',
      from: 'bottom',
      face_down: false,
    })
  })

  it('clamps only the private look into 1..30, and sends nothing on a cancel', () => {
    const { api, send } = makeTable()
    answer('45')
    api.lookTop()
    expect(send).toHaveBeenLastCalledWith({ type: 'look_top', n: 30 })
    answer('0')
    api.lookTop()
    expect(send).toHaveBeenLastCalledWith({ type: 'look_top', n: 1 })
    send.mockClear()
    answer(null)
    api.lookTop()
    expect(send).not.toHaveBeenCalled()
  })

  it('accepts the full 1..30 range for mill, exile and reveal', () => {
    const { api, send } = makeTable()
    answer('30')
    api.mill()
    expect(send).toHaveBeenLastCalledWith(expect.objectContaining({ zone: 'graveyard', n: 30 }))
    answer(' 1 ')
    api.exileTop()
    expect(send).toHaveBeenLastCalledWith(expect.objectContaining({ zone: 'exile', n: 1 }))
    answer('30')
    api.revealTop()
    expect(send).toHaveBeenLastCalledWith({ type: 'reveal_top', n: 30 })
  })

  // Public, irreversible moves: a clamped answer would move cards the player never asked for.
  it.each([['0'], ['-2'], ['31'], ['50'], ['lots'], ['2.5'], ['']])(
    'moves nothing for a mill / exile / reveal answer of %j, and says why',
    (raw) => {
      const { api, store, send } = makeTable()
      for (const verb of [api.mill, api.exileTop, api.revealTop]) {
        store.clearError()
        answer(raw)
        verb()
        expect(send).not.toHaveBeenCalled()
        expect(store.lastError?.message).toBe('Enter a number from 1 to 30')
      }
    },
  )

  it('moves nothing and says nothing when the count prompt is cancelled', () => {
    const { api, store, send } = makeTable()
    for (const verb of [api.mill, api.exileTop, api.revealTop]) {
      answer(null)
      verb()
    }
    expect(send).not.toHaveBeenCalled()
    expect(store.lastError).toBeNull()
  })

  it('reveals the top in place, stops, and sets the standing reveal both ways', () => {
    const { api, send } = makeTable()
    answer('3')
    api.revealTop()
    expect(send).toHaveBeenLastCalledWith({ type: 'reveal_top', n: 3 })
    api.stopRevealing()
    expect(send).toHaveBeenLastCalledWith({ type: 'reveal_top', n: 0 })
    api.keepTopRevealed(true)
    expect(send).toHaveBeenLastCalledWith({ type: 'keep_top_revealed', on: true })
    api.keepTopRevealed(false)
    expect(send).toHaveBeenLastCalledWith({ type: 'keep_top_revealed', on: false })
  })

  it('offers "stop revealing" only while a one-shot reveal can be showing', () => {
    const { api, store } = makeTable()
    const mine = (over: Partial<PlaySeatSnapshot>) => seat({ id: ME, ...over })
    expect(api.canStopRevealing.value).toBe(false)

    // A one-shot reveal of two: stoppable.
    store.handleMessage({
      type: 'patch',
      patch: patch(2, {
        seats: [mine({ library_top: [801, 802] })],
        cards: [card(801, 'library'), card(802, 'library')],
      }),
    })
    expect(api.canStopRevealing.value).toBe(true)

    // The one-shot ends and the standing rule goes on: one card shows, but it is the rule's
    // — `reveal_top { n: 0 }` would only be refused.
    store.handleMessage({
      type: 'patch',
      patch: patch(3, {
        seats: [mine({ library_top: [801], keeps_top_revealed: true })],
        removed: [802],
      }),
    })
    expect(api.myKeepsTopRevealed.value).toBe(true)
    expect(api.canStopRevealing.value).toBe(false)

    // A one-shot of three on top of the standing rule: stoppable again.
    store.handleMessage({
      type: 'patch',
      patch: patch(4, {
        seats: [mine({ library_top: [801, 803, 804], keeps_top_revealed: true })],
        cards: [card(803, 'library'), card(804, 'library')],
      }),
    })
    expect(api.canStopRevealing.value).toBe(true)
  })

  it.each([
    ['the game is finished', snapshot({ status: 'finished', winner: ME })],
    // `canAct`'s other two gates: a seat that conceded, and a spectator (no seat of mine).
    [
      'my seat conceded',
      snapshot({
        seats: [
          seat({ id: ME, out: true }),
          seat({ id: BO, seat_index: 1, name: 'Bo', hand: null, battlefield: [] }),
        ],
      }),
    ],
    ['I only watch', snapshot({ viewer_seat: null })],
  ])('stands every library verb down once %s, and asks nothing', (_, state) => {
    const { api, send } = makeTable(state)
    const prompt = vi.spyOn(window, 'prompt').mockReturnValue('3')
    api.mill()
    api.exileTop()
    api.playTopFaceDown()
    api.bottomToGraveyard()
    api.drawFromBottom()
    api.revealTop()
    api.stopRevealing()
    api.keepTopRevealed(true)
    api.lookTop()
    api.searchLibrary()
    expect(api.askFromTop()).toBeNull()
    expect(prompt).not.toHaveBeenCalled()
    expect(send).not.toHaveBeenCalled()
  })
})

describe('usePlayLibrary, N-th from the top', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
  })

  afterEach(() => {
    while (mounted.length) mounted.pop()?.unmount()
    vi.restoreAllMocks()
  })

  it('puts a card from the menu N-th from the top of the library', () => {
    const { api, send } = makeTable()
    answer('7')
    api.runMenuAction('to_library_nth', api.store.card(111)!)
    expect(send).toHaveBeenLastCalledWith({
      type: 'move_card',
      card: 111,
      zone: 'library',
      placement: { from_top: 7 },
      x: null,
      y: null,
      face_down: null,
    })
  })

  it.each([['0'], ['seven'], ['401'], [''], [null]])('sends nothing for the answer %j', (raw) => {
    const { api, send } = makeTable()
    answer(raw)
    api.runMenuAction('to_library_nth', api.store.card(101)!)
    expect(send).not.toHaveBeenCalled()
  })
})

describe('usePlayLibrary, a revealed library top', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
  })

  afterEach(() => {
    while (mounted.length) mounted.pop()?.unmount()
    vi.restoreAllMocks()
  })

  it("lists a seat's revealed top in order and closes a viewer on it once nothing shows", async () => {
    const { api, store } = makeTable()
    expect(store.cardsIn(BO, 'library')).toEqual([])

    // Bo reveals the top two: the cards arrive for everyone, and Bo's seat lists them.
    store.handleMessage({
      type: 'patch',
      patch: patch(2, {
        seats: [seat({ id: BO, seat_index: 1, name: 'Bo', hand: null, library_top: [902, 901] })],
        cards: [card(901, 'library', BO), card(902, 'library', BO)],
      }),
    })
    expect(store.cardsIn(BO, 'library').map((c) => c.id)).toEqual([902, 901])
    api.openRevealedTop(BO)
    await nextTick()
    expect(api.viewer.value).toEqual({ kind: 'zone', seatId: BO, zone: 'library' })

    // They draw one: the drawn card leaves everyone's view, one still shows — stay open.
    store.handleMessage({
      type: 'patch',
      patch: patch(3, {
        seats: [seat({ id: BO, seat_index: 1, name: 'Bo', hand: null, library_top: [901] })],
        removed: [902],
      }),
    })
    await nextTick()
    expect(store.cardsIn(BO, 'library').map((c) => c.id)).toEqual([901])
    expect(api.viewer.value).not.toBeNull()

    // They stop revealing: nothing is left to look at, and the dialog goes with it.
    store.handleMessage({
      type: 'patch',
      patch: patch(4, {
        seats: [seat({ id: BO, seat_index: 1, name: 'Bo', hand: null, library_top: [] })],
        removed: [901],
      }),
    })
    await nextTick()
    expect(store.cardsIn(BO, 'library')).toEqual([])
    expect(api.viewer.value).toBeNull()
  })

  it('keeps revealed library cards out of every other zone list', () => {
    const { store, api } = makeTable(
      snapshot({
        seats: [seat({ id: ME, library_top: [801] }), seat({ id: BO, seat_index: 1 })],
        cards: [card(101, 'hand'), card(111, 'battlefield'), card(801, 'library')],
      }),
    )
    expect(api.myLibraryTop.value.map((c) => c.id)).toEqual([801])
    expect(store.cardsIn(ME, 'hand').map((c) => c.id)).toEqual([101])
    expect(store.cardsIn(ME, 'battlefield').map((c) => c.id)).toEqual([111])
    // A revealed library card is never a hand selection, whatever was last clicked.
    api.selectedId.value = 801
    expect(api.selectedHandCard.value).toBeNull()
  })
})
