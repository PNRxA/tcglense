import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { defineComponent, h } from 'vue'
import { mount } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'
import { usePlayTable, type PlayTableApi } from '@/composables/usePlayTable'
import { usePlayRoomStore } from '@/stores/playRoom'
import type { PlayCardView, PlayPatch, PlaySeatSnapshot, PlaySnapshot } from '@/lib/api/play'

// Multi-select, driven through the real table engine and the real store.
//
// The lesson these are written against: a client spec that mocks `send` and checks one action
// at a time misses a flow that sends the wrong *sequence*. So every flow here asserts the whole
// list of frames that went out, and the selection is folded through real `patch` frames rather
// than poked into place.

const ME = 1
const THEM = 2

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
    hand_count: 0,
    hand: null,
    battlefield: [],
    graveyard: [],
    exile: [],
    command: [],
    sideboard_count: 0,
    sideboard: [],
    ...overrides,
  }
}

function card(
  id: number,
  zone: PlayCardView['zone'],
  owner = ME,
  overrides: Partial<PlayCardView> = {},
): PlayCardView {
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
    owner,
    controller: owner,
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

function snapshot(overrides: Partial<PlaySnapshot> = {}): PlaySnapshot {
  return {
    version: 1,
    status: 'playing',
    format: 'commander',
    starting_life: 40,
    viewer_seat: ME,
    seats: [
      seat({
        id: ME,
        hand: [101, 102],
        hand_count: 2,
        battlefield: [111, 112, 113],
        graveyard: [121, 122],
      }),
      seat({ id: THEM, seat_index: 1, name: 'Bo', hand_count: 3, battlefield: [211] }),
    ],
    cards: [
      card(101, 'hand'),
      card(102, 'hand'),
      card(111, 'battlefield'),
      card(112, 'battlefield', ME, { tapped: true }),
      card(113, 'battlefield'),
      card(121, 'graveyard'),
      card(122, 'graveyard'),
      card(211, 'battlefield', THEM),
    ],
    turn: { number: 1, active_seat: ME, phase: 'main1' },
    table: { monarch: null, initiative: null, day_night: null },
    log: [],
    winner: null,
    ...overrides,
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
  return { api, store, send, selection: api.selection }
}

/** Fold a patch through the store exactly as the socket would. */
function patch(store: ReturnType<typeof usePlayRoomStore>, over: Partial<PlayPatch>) {
  const next: PlayPatch = {
    version: store.version + 1,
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
  store.handleMessage({ type: 'patch', patch: next })
}

/** A press-and-release on a card that never travelled, with modifier keys if asked. */
function click(api: PlayTableApi, id: number, mods: Partial<PointerEventInit> = {}) {
  const target = document.createElement('button')
  const down = new Event('pointerdown')
  Object.assign(down, { button: 0, clientX: 5, clientY: 5, pointerId: 1, pointerType: 'mouse' })
  Object.defineProperty(down, 'currentTarget', { value: target })
  const card = api.store.card(id)!
  api.startCardDrag(down as PointerEvent, card, card.zone)
  const up = new Event('pointerup')
  Object.assign(up, { clientX: 5, clientY: 5, shiftKey: false, ctrlKey: false, metaKey: false })
  Object.assign(up, mods)
  window.dispatchEvent(up)
}

function key(k: string) {
  window.dispatchEvent(new KeyboardEvent('keydown', { key: k }))
}

const ids = (cards: PlayCardView[]) => cards.map((c) => c.id)

describe('usePlaySelection', () => {
  beforeEach(() => setActivePinia(createPinia()))
  afterEach(() => {
    while (mounted.length) mounted.pop()?.unmount()
  })

  it('toggles cards in and out with a modifier click, sending nothing', () => {
    const { api, selection, send } = makeTable()
    click(api, 111, { shiftKey: true })
    click(api, 113, { ctrlKey: true })
    expect(ids(selection.cards.value)).toEqual([111, 113])
    expect(selection.active.value).toBe(true)
    click(api, 111, { metaKey: true })
    expect(ids(selection.cards.value)).toEqual([113])
    // One card is not a multi-selection on a desktop: the single-card verbs stay in charge.
    expect(selection.active.value).toBe(false)
    expect(send).not.toHaveBeenCalled()
  })

  it('starts from the card a plain click picked a moment before', () => {
    const { api, selection, send } = makeTable()
    click(api, 101) // a hand card: a plain click just selects it
    click(api, 102, { shiftKey: true })
    expect(ids(selection.cards.value)).toEqual([101, 102])
    expect(send).not.toHaveBeenCalled()
  })

  it('replaces the selection when a card in another zone is picked', () => {
    const { api, selection } = makeTable()
    selection.toggle(api.store.card(111)!)
    selection.toggle(api.store.card(113)!)
    selection.toggle(api.store.card(101)!)
    expect(selection.zone.value).toBe('hand')
    expect(ids(selection.cards.value)).toEqual([101])
  })

  it("never selects someone else's card", () => {
    const { api, selection } = makeTable()
    selection.toggle(api.store.card(211)!)
    expect(selection.cards.value).toEqual([])
    expect(selection.canSelect(api.store.card(211)!)).toBe(false)
  })

  it('selects nothing for a spectator', () => {
    const { api, selection } = makeTable(snapshot({ viewer_seat: null }))
    selection.toggle(api.store.card(111)!)
    selection.startSelecting(api.store.card(113)!)
    expect(selection.cards.value).toEqual([])
  })

  it('drops a card that a patch moved, deleted, or gave to someone else', () => {
    const { api, store, selection } = makeTable()
    for (const id of [111, 112, 113]) selection.toggle(api.store.card(id)!)
    expect(selection.cards.value).toHaveLength(3)

    // 111 dies (it is now a graveyard card, not a battlefield one).
    patch(store, { cards: [card(111, 'graveyard')] })
    expect(ids(selection.cards.value)).toEqual([112, 113])

    // 112 changes controller (an opponent took it).
    patch(store, { cards: [card(112, 'battlefield', ME, { controller: THEM })] })
    expect(ids(selection.cards.value)).toEqual([113])

    // 113 leaves the table altogether (a token that died).
    patch(store, { removed: [113] })
    expect(selection.cards.value).toEqual([])
    expect(selection.zone.value).toBeNull()
  })

  it('selects nothing once the game is over', () => {
    const { api, store, selection } = makeTable()
    selection.toggle(api.store.card(111)!)
    selection.toggle(api.store.card(113)!)
    patch(store, { status: 'finished', winner: ME })
    expect(selection.cards.value).toEqual([])
    expect(selection.showBar.value).toBe(false)
  })

  it('clears on Escape', () => {
    const { api, selection } = makeTable()
    selection.toggle(api.store.card(111)!)
    selection.toggle(api.store.card(113)!)
    key('Escape')
    expect(selection.cards.value).toEqual([])
  })

  it('touch select mode: one card is enough, and taps toggle instead of tapping', () => {
    const { api, selection, send } = makeTable()
    selection.startSelecting(api.store.card(111)!)
    expect(selection.active.value).toBe(true)
    expect(selection.showBar.value).toBe(true)
    click(api, 113)
    expect(ids(selection.cards.value)).toEqual([111, 113])
    expect(send).not.toHaveBeenCalled()
    selection.clear()
    expect(selection.touchMode.value).toBe(false)
  })
})

describe('selection flows', () => {
  beforeEach(() => setActivePinia(createPinia()))
  afterEach(() => {
    while (mounted.length) mounted.pop()?.unmount()
  })

  it('sends three selected permanents to the graveyard as one move_cards, then clears', () => {
    const { api, selection, send } = makeTable()
    for (const id of [111, 112, 113]) click(api, id, { shiftKey: true })
    selection.run('to_graveyard')
    expect(send.mock.calls).toEqual([
      [
        {
          type: 'move_cards',
          cards: [111, 112, 113],
          zone: 'graveyard',
          placement: 'top',
          face_down: null,
        },
      ],
    ])
    expect(selection.cards.value).toEqual([])
  })

  it('taps a mixed selection with one tap_cards on T, keeping the selection', () => {
    const { api, selection, send } = makeTable()
    for (const id of [111, 112, 113]) selection.toggle(api.store.card(id)!)
    key('t')
    expect(send.mock.calls).toEqual([[{ type: 'tap_cards', cards: [111, 113], tapped: true }]])
    expect(selection.cards.value).toHaveLength(3)
  })

  it('counts a selection with one counter_cards', () => {
    const { api, selection, send } = makeTable()
    for (const id of [111, 113]) selection.toggle(api.store.card(id)!)
    selection.run('plus_one')
    expect(send.mock.calls).toEqual([
      [{ type: 'counter_cards', cards: [111, 113], name: '+1/+1', delta: 1 }],
    ])
  })

  it('names a custom counter once, through the same clamp as one card', () => {
    const { api, selection, send } = makeTable()
    vi.spyOn(window, 'prompt').mockReturnValue('  a very long counter name indeed yes  ')
    for (const id of [111, 113]) selection.toggle(api.store.card(id)!)
    selection.run('counter_add')
    expect(send).toHaveBeenCalledWith({
      type: 'counter_cards',
      cards: [111, 113],
      name: 'a very long counter name',
      delta: 1,
    })
    vi.restoreAllMocks()
  })

  it('refuses a new counter name the engine would refuse, and sends nothing', () => {
    const { api, selection, send } = makeTable()
    for (const id of [111, 113]) selection.toggle(api.store.card(id)!)
    // 13 four-byte characters: within 24 characters, past the engine's 48 bytes.
    vi.spyOn(window, 'prompt').mockReturnValue('\u{1f600}'.repeat(13))
    selection.run('counter_add')
    expect(send).not.toHaveBeenCalled()
    expect(api.store.lastError).toMatchObject({ id: null, code: 'invalid_counter_name' })
    vi.restoreAllMocks()
  })

  it('drops the whole selection on a zone the dragged card lands on', () => {
    const { api, selection, send } = makeTable()
    for (const id of [101, 102]) selection.toggle(api.store.card(id)!)
    const pile = document.createElement('div')
    pile.dataset.playDrop = 'graveyard'
    document.body.appendChild(pile)
    const original = document.elementFromPoint
    document.elementFromPoint = () => pile
    try {
      const down = new Event('pointerdown')
      Object.assign(down, { button: 0, clientX: 0, clientY: 0, pointerId: 1 })
      api.startCardDrag(down as PointerEvent, api.store.card(102)!, 'hand')
      const move = new Event('pointermove')
      Object.assign(move, { clientX: 100, clientY: 100 })
      window.dispatchEvent(move)
      const up = new Event('pointerup')
      Object.assign(up, { clientX: 100, clientY: 100 })
      window.dispatchEvent(up)
    } finally {
      document.elementFromPoint = original
      pile.remove()
    }
    expect(send.mock.calls).toEqual([
      [
        {
          type: 'move_cards',
          cards: [101, 102],
          zone: 'graveyard',
          placement: 'top',
          face_down: null,
        },
      ],
    ])
  })

  it('shuffles the graveyard into the library: move_cards, then shuffle, in that order', () => {
    const { selection, send } = makeTable()
    selection.runZoneVerb('graveyard_shuffle_into_library')
    expect(send.mock.calls).toEqual([
      [
        {
          type: 'move_cards',
          cards: [121, 122],
          zone: 'library',
          placement: 'top',
          face_down: null,
        },
      ],
      [{ type: 'shuffle' }],
    ])
  })

  it('stops a multi-frame verb at a frame the socket would not take', () => {
    const { selection, send } = makeTable()
    send.mockReturnValue(null)
    selection.runZoneVerb('hand_wheel')
    expect(send).toHaveBeenCalledTimes(1)
  })

  it('redraws the hand with exactly one redraw_hand', () => {
    const { selection, send } = makeTable()
    selection.runZoneVerb('hand_redraw')
    expect(send.mock.calls).toEqual([[{ type: 'redraw_hand', n: null }]])
  })

  it('keeps a plain click and a bare T exactly single-card', () => {
    const { api, send } = makeTable()
    click(api, 111)
    expect(send.mock.calls).toEqual([[{ type: 'tap', card: 111, tapped: true }]])
    send.mockClear()
    api.hoveredId.value = 113
    key('t')
    expect(send.mock.calls).toEqual([[{ type: 'tap', card: 113, tapped: true }]])
  })

  it('lets a plain click end a multi-selection and act on just that card', () => {
    const { api, selection, send } = makeTable()
    for (const id of [111, 113]) selection.toggle(api.store.card(id)!)
    click(api, 113)
    expect(selection.cards.value).toEqual([])
    expect(send.mock.calls).toEqual([[{ type: 'tap', card: 113, tapped: true }]])
  })
})

/** Drag a card from its zone and drop it on a `[data-play-drop]` of `zone`. */
function dragOnto(api: PlayTableApi, id: number, zone: string) {
  const target = document.createElement('div')
  target.dataset.playDrop = zone
  document.body.appendChild(target)
  const original = document.elementFromPoint
  document.elementFromPoint = () => target
  try {
    const card = api.store.card(id)!
    const down = new Event('pointerdown')
    Object.assign(down, { button: 0, clientX: 0, clientY: 0, pointerId: 1 })
    api.startCardDrag(down as PointerEvent, card, card.zone)
    const move = new Event('pointermove')
    Object.assign(move, { clientX: 100, clientY: 100 })
    window.dispatchEvent(move)
    const over = api.drag.value?.over ?? null
    const up = new Event('pointerup')
    Object.assign(up, { clientX: 100, clientY: 100 })
    window.dispatchEvent(up)
    return over
  } finally {
    document.elementFromPoint = original
    target.remove()
  }
}

describe('selection regressions', () => {
  beforeEach(() => setActivePinia(createPinia()))
  afterEach(() => {
    while (mounted.length) mounted.pop()?.unmount()
  })

  it('plays a dragged hand selection onto the board as one move_cards, then clears', () => {
    const { api, selection, send } = makeTable()
    for (const id of [101, 102]) selection.toggle(api.store.card(id)!)
    const over = dragOnto(api, 102, 'battlefield')
    expect(over).toBe('battlefield')
    expect(send.mock.calls).toEqual([
      [
        {
          type: 'move_cards',
          cards: [101, 102],
          zone: 'battlefield',
          placement: null,
          face_down: null,
        },
      ],
    ])
    expect(selection.cards.value).toEqual([])
  })

  it('repositions just the dragged card when a board selection is dragged within the board', () => {
    const { api, selection, send } = makeTable()
    for (const id of [111, 113]) selection.toggle(api.store.card(id)!)
    dragOnto(api, 113, 'battlefield')
    const types = send.mock.calls.map(([frame]) => frame.type)
    expect(new Set(types)).toEqual(new Set(['set_position']))
    expect(send.mock.calls.every(([frame]) => 'card' in frame && frame.card === 113)).toBe(true)
    expect(selection.cards.value).toHaveLength(2)
  })

  it('forgets a card for good once it drops out, even if it comes back', () => {
    const { api, store, selection } = makeTable()
    for (const id of [111, 113]) selection.toggle(api.store.card(id)!)
    patch(store, { cards: [card(111, 'graveyard')] })
    patch(store, { cards: [card(111, 'battlefield')] })
    expect(ids(selection.cards.value)).toEqual([113])
  })

  it('clears the single selection with the multi one, so it never seeds a later shift-click', () => {
    const { api, selection } = makeTable()
    click(api, 101) // a plain click: the hand action bar's card
    expect(api.selectedId.value).toBe(101)
    key('Escape')
    expect(api.selectedId.value).toBeNull()
    click(api, 102, { shiftKey: true })
    expect(ids(selection.cards.value)).toEqual([102])

    // …and a batch move and Done both leave no single selection behind either.
    click(api, 101)
    click(api, 102, { shiftKey: true })
    selection.run('to_graveyard')
    expect(api.selectedId.value).toBeNull()
    click(api, 111)
    selection.clear()
    expect(api.selectedId.value).toBeNull()
  })
})

describe('selection after the merge with main', () => {
  beforeEach(() => setActivePinia(createPinia()))
  afterEach(() => {
    while (mounted.length) mounted.pop()?.unmount()
  })

  it('selects nothing and sends no zone verb for a seat that conceded', () => {
    const base = snapshot()
    const { api, selection, send } = makeTable({
      ...base,
      seats: base.seats.map((s) => (s.id === ME ? { ...s, out: true } : s)),
    })
    selection.toggle(api.store.card(111)!)
    selection.startSelecting(api.store.card(113)!)
    click(api, 112, { shiftKey: true })
    expect(selection.cards.value).toEqual([])
    expect(selection.showBar.value).toBe(false)
    selection.runZoneVerb('permanents_to_graveyard')
    selection.runZoneVerb('hand_redraw')
    expect(send).not.toHaveBeenCalled()
  })

  it('never selects a sideboard card or a revealed library top', () => {
    const base = snapshot()
    const { api, selection } = makeTable({
      ...base,
      seats: base.seats.map((s) =>
        s.id === ME ? { ...s, sideboard: [131], sideboard_count: 1, library_top: [141] } : s,
      ),
      cards: [...base.cards, card(131, 'sideboard'), card(141, 'library')],
    })
    selection.toggle(api.store.card(131)!)
    expect(selection.cards.value).toEqual([])
    selection.toggle(api.store.card(141)!)
    expect(selection.cards.value).toEqual([])
    expect(selection.canSelect(api.store.card(131)!)).toBe(false)
  })

  it('wraths a borrowed permanent with mine, never one of mine that someone else holds', () => {
    const base = snapshot()
    const { selection, send } = makeTable({
      ...base,
      seats: base.seats.map((s) =>
        s.id === ME
          ? { ...s, battlefield: [111, 112, 113, 212] }
          : { ...s, battlefield: [211, 114] },
      ),
      cards: [
        ...base.cards,
        // Theirs, controlled by me: mine to move (it goes to their graveyard).
        card(212, 'battlefield', THEM, { controller: ME }),
        // Mine, controlled by them: not mine to move.
        card(114, 'battlefield', ME, { controller: THEM }),
      ],
    })
    selection.runZoneVerb('permanents_to_graveyard')
    expect(send.mock.calls).toEqual([
      [
        {
          type: 'move_cards',
          cards: [111, 112, 113, 212],
          zone: 'graveyard',
          placement: 'top',
          face_down: null,
        },
      ],
    ])
  })

  it('removes a counter only where there is one, and sends nothing when no card has it', () => {
    const base = snapshot()
    const { api, selection, send } = makeTable({
      ...base,
      cards: base.cards.map((c) => (c.id === 111 ? { ...c, counters: { '+1/+1': 2 } } : c)),
    })
    vi.spyOn(window, 'prompt').mockReturnValue('+1/+1')
    for (const id of [111, 113]) selection.toggle(api.store.card(id)!)
    selection.run('counter_remove')
    expect(send.mock.calls).toEqual([
      [{ type: 'counter_cards', cards: [111], name: '+1/+1', delta: -1 }],
    ])
    send.mockClear()
    vi.spyOn(window, 'prompt').mockReturnValue('charge')
    selection.run('counter_remove')
    expect(send).not.toHaveBeenCalled()
    vi.restoreAllMocks()
  })

  it('an all-tapped selection untaps on T — never an empty frame', () => {
    const base = snapshot()
    const { api, selection, send } = makeTable({
      ...base,
      cards: base.cards.map((c) => (c.zone === 'battlefield' ? { ...c, tapped: true } : c)),
    })
    for (const id of [111, 113]) selection.toggle(api.store.card(id)!)
    key('t')
    expect(send.mock.calls).toEqual([[{ type: 'tap_cards', cards: [111, 113], tapped: false }]])
  })

  it('puts the selection back when the engine refuses the batch move, banner and all', () => {
    const { api, store, selection, send } = makeTable()
    send.mockReturnValue(7)
    for (const id of [111, 113]) selection.toggle(api.store.card(id)!)
    selection.run('to_exile')
    expect(selection.cards.value).toEqual([])
    // An unrelated refusal changes nothing…
    store.handleMessage({ type: 'error', id: 3, code: 'invalid', message: 'nope' })
    expect(selection.cards.value).toEqual([])
    // …the batch's own puts the selection back, and the banner carries it like any refusal.
    store.handleMessage({ type: 'error', id: 7, code: 'not_your_card', message: 'not yours' })
    expect(ids(selection.cards.value)).toEqual([111, 113])
    expect(store.lastError?.id).toBe(7)
  })
})

describe('selection after the second merge with main', () => {
  beforeEach(() => setActivePinia(createPinia()))
  afterEach(() => {
    while (mounted.length) mounted.pop()?.unmount()
  })

  it('drops a re-minted card (old id removed, fresh id arrives) and never picks up either id', () => {
    const { api, store, selection, send } = makeTable()
    for (const id of [101, 102]) selection.toggle(api.store.card(id)!)
    // The server re-mints 101: its old id comes as `removed`, the card under a fresh one.
    patch(store, { removed: [101], cards: [card(901, 'hand')] })
    expect(ids(selection.cards.value)).toEqual([102])
    // Even if a later card happened to reuse the dead id, it is not selected.
    patch(store, { cards: [card(101, 'hand')] })
    expect(ids(selection.cards.value)).toEqual([102])
    selection.startSelecting()
    selection.run('to_graveyard')
    expect(send.mock.calls).toEqual([
      [{ type: 'move_cards', cards: [102], zone: 'graveyard', placement: 'top', face_down: null }],
    ])
  })

  it('never restores a dead id when a batch is refused', () => {
    const { api, store, selection, send } = makeTable()
    send.mockReturnValue(9)
    for (const id of [101, 102]) selection.toggle(api.store.card(id)!)
    selection.run('to_exile')
    patch(store, { removed: [101], cards: [card(901, 'hand')] })
    store.handleMessage({ type: 'error', id: 9, code: 'invalid', message: 'no' })
    expect(ids(selection.cards.value)).toEqual([102])
  })

  it('selects my own face-down exiled cards for moves, but offers and sends them no counters', () => {
    const base = snapshot()
    const { api, selection, send } = makeTable({
      ...base,
      seats: base.seats.map((s) => (s.id === ME ? { ...s, exile: [151, 152, 153] } : s)),
      cards: [
        ...base.cards,
        card(151, 'exile', ME, { face_down: true }),
        card(152, 'exile', ME, { face_down: true, visible_to: ME }),
        card(153, 'exile', ME, { counters: { time: 2 } }),
      ],
    })
    for (const id of [151, 152]) selection.toggle(api.store.card(id)!)
    expect(ids(selection.cards.value)).toEqual([151, 152])
    const actionIds = selection.actions.value.map((a) => a.id)
    expect(actionIds).toContain('to_hand')
    expect(actionIds).not.toContain('counter_add')
    expect(actionIds).not.toContain('counter_remove')

    // Mixed with a face-up exiled card: counters are offered, and go to that card alone.
    selection.toggle(api.store.card(153)!)
    vi.spyOn(window, 'prompt').mockReturnValue('time')
    selection.run('counter_remove')
    expect(send.mock.calls).toEqual([
      [{ type: 'counter_cards', cards: [153], name: 'time', delta: -1 }],
    ])
    vi.restoreAllMocks()
  })

  it("never selects someone else's face-down exiled card, even one I may look at", () => {
    const base = snapshot()
    const { api, selection } = makeTable({
      ...base,
      cards: [...base.cards, card(251, 'exile', THEM, { face_down: true, visible_to: ME })],
    })
    selection.toggle(api.store.card(251)!)
    expect(selection.cards.value).toEqual([])
  })

  it('counts a graveyard selection with one counter_cards, as the single menu now allows', () => {
    const { api, selection, send } = makeTable()
    for (const id of [121, 122]) selection.toggle(api.store.card(id)!)
    expect(selection.actions.value.map((a) => a.id)).toContain('counter_add')
    vi.spyOn(window, 'prompt').mockReturnValue('time')
    selection.run('counter_add')
    expect(send.mock.calls).toEqual([
      [{ type: 'counter_cards', cards: [121, 122], name: 'time', delta: 1 }],
    ])
    vi.restoreAllMocks()
  })

  it('offers no counters for a hand selection', () => {
    const { api, selection } = makeTable()
    for (const id of [101, 102]) selection.toggle(api.store.card(id)!)
    const actionIds = selection.actions.value.map((a) => a.id)
    expect(actionIds).not.toContain('counter_add')
    expect(actionIds).not.toContain('plus_one')
  })

  it('exiles a hand selection face down with one move_cards, as the single menu offers', () => {
    const { api, selection, send } = makeTable()
    for (const id of [101, 102]) selection.toggle(api.store.card(id)!)
    selection.run('to_exile_face_down')
    expect(send.mock.calls).toEqual([
      [{ type: 'move_cards', cards: [101, 102], zone: 'exile', placement: 'top', face_down: true }],
    ])
  })
})

describe('selection after the hands-and-reveals merge', () => {
  beforeEach(() => setActivePinia(createPinia()))
  afterEach(() => {
    while (mounted.length) mounted.pop()?.unmount()
  })

  it("never selects another seat's revealed or shown hand card — it is only to be looked at", () => {
    const base = snapshot()
    const { api, selection } = makeTable({
      ...base,
      seats: base.seats.map((s) => (s.id === THEM ? { ...s, hand: [261, 262] } : s)),
      cards: [
        ...base.cards,
        card(261, 'hand', THEM, { revealed: true }),
        card(262, 'hand', THEM, { shown_to: [ME] }),
      ],
    })
    for (const id of [261, 262]) selection.toggle(api.store.card(id)!)
    expect(selection.cards.value).toEqual([])
    expect(selection.canSelect(api.store.card(261)!)).toBe(false)
    // A modifier click on one is no selection either, and a selection of mine stays mine.
    selection.toggle(api.store.card(101)!)
    selection.toggle(api.store.card(261)!)
    expect(ids(selection.cards.value)).toEqual([101])
  })

  it('moves my whole hand, revealed and privately shown cards included', () => {
    const base = snapshot()
    const state = {
      ...base,
      seats: base.seats.map((s) =>
        s.id === ME ? { ...s, hand: [101, 102, 103], hand_count: 3 } : s,
      ),
      cards: [
        ...base.cards.map((c) => (c.id === 101 ? { ...c, revealed: true } : c)),
        card(103, 'hand', ME, { shown_to: [THEM] }),
      ],
    }
    const discard = makeTable(state)
    discard.selection.runZoneVerb('hand_to_graveyard')
    discard.selection.runZoneVerb('hand_to_library_bottom')
    discard.selection.runZoneVerb('hand_wheel')
    discard.selection.runZoneVerb('hand_redraw')
    const all = [101, 102, 103]
    expect(discard.send.mock.calls).toEqual([
      [{ type: 'move_cards', cards: all, zone: 'graveyard', placement: 'top', face_down: null }],
      [{ type: 'move_cards', cards: all, zone: 'library', placement: 'bottom', face_down: null }],
      [{ type: 'move_cards', cards: all, zone: 'graveyard', placement: 'top', face_down: null }],
      [{ type: 'draw', n: 7 }],
      [{ type: 'redraw_hand', n: null }],
    ])
  })
})
