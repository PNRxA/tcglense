import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { defineComponent, h } from 'vue'
import { mount } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'
import { usePlayTable, type PlayTableApi } from '@/composables/usePlayTable'
import { usePlayRoomStore } from '@/stores/playRoom'
import type { PlayCardView, PlaySeatSnapshot, PlaySnapshot } from '@/lib/api/play'

// The table engine on its own — the rules that are about *input*, not about markup.
//
// Two of them only ever show up on a device the unit suite doesn't have: a finger produces a
// `pointerenter` on its way into a tap (so honouring hover covered a phone in a full-screen
// card), and a `focus` carries no pointer type at all (so the tap that follows would have
// re-opened it). Both are asserted here rather than in a component, because the decision lives
// in one function and a component test would only be testing that it was called.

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

function card(id: number, zone: PlayCardView['zone'], owner = 1): PlayCardView {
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
    revealed: false,
    counters: {},
    x: 0.5,
    y: 0.5,
    attached_to: null,
    power_toughness: null,
    commander_casts: 0,
  }
}

function snapshot(overrides: Partial<PlaySnapshot> = {}): PlaySnapshot {
  return {
    version: 1,
    status: 'playing',
    format: 'commander',
    starting_life: 40,
    viewer_seat: 1,
    seats: [seat({ id: 1 })],
    cards: [card(101, 'hand'), card(111, 'battlefield')],
    turn: { number: 1, active_seat: 1, phase: 'main1' },
    log: [],
    table: { monarch: null, initiative: null, day_night: null },
    winner: null,
    ...overrides,
  }
}

/** jsdom has no media engine at all, so the layout queries are answered by hand. */
function stubMatchMedia(answer: (query: string) => boolean) {
  Object.defineProperty(window, 'matchMedia', {
    configurable: true,
    writable: true,
    value: (query: string) => ({
      media: query,
      matches: answer(query),
      addEventListener: () => {},
      removeEventListener: () => {},
    }),
  })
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

/** A stand-in for the card element a hover would be anchored to. */
const anchor = null

describe('usePlayTable', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
  })

  afterEach(() => {
    while (mounted.length) mounted.pop()?.unmount()
    Reflect.deleteProperty(window, 'matchMedia')
  })

  it('opens the hover preview for a mouse', () => {
    const { api } = makeTable()
    api.hoverCard(api.store.card(101)!, anchor, 'mouse')
    expect(api.preview.value?.card.id).toBe(101)
  })

  it('opens no preview for a finger', () => {
    // A touch `pointerenter` is a tap arriving, not a request to see the card full size.
    const { api } = makeTable()
    api.hoverCard(api.store.card(101)!, anchor, 'touch')
    expect(api.preview.value).toBeNull()
    expect(api.coarsePointer.value).toBe(true)
    // ...and it still records what is under the finger, which the shortcuts read.
    expect(api.hoveredId.value).toBe(101)
  })

  it('opens no preview for a pen either', () => {
    const { api } = makeTable()
    api.hoverCard(api.store.card(101)!, anchor, 'pen')
    expect(api.preview.value).toBeNull()
  })

  it('keeps a focus from re-opening what a tap just suppressed', () => {
    // `focus` has no pointer type, and on touch the tap focuses the card it hit — so without
    // remembering the last pointer, every tap would still end in a full-screen preview.
    const { api } = makeTable()
    const event = new Event('pointerdown', { bubbles: true })
    Object.assign(event, { pointerType: 'touch' })
    window.dispatchEvent(event)
    api.hoverCard(api.store.card(101)!, anchor)
    expect(api.preview.value).toBeNull()
  })

  it('goes back to hovering when a mouse takes over', () => {
    const { api } = makeTable()
    api.hoverCard(api.store.card(101)!, anchor, 'touch')
    expect(api.preview.value).toBeNull()
    api.hoverCard(api.store.card(101)!, anchor, 'mouse')
    expect(api.preview.value?.card.id).toBe(101)
  })

  it('reads the layout off media queries', () => {
    stubMatchMedia((query) => query.includes('max-width') || query.includes('coarse'))
    const { api } = makeTable()
    expect(api.isPhone.value).toBe(true)
    expect(api.isShort.value).toBe(false)
    // A coarse-pointer device starts out not hovering, before any event has arrived.
    expect(api.coarsePointer.value).toBe(true)
  })

  it('stays on the desktop layout where there is no media engine at all', () => {
    const { api } = makeTable()
    expect(api.isPhone.value).toBe(false)
    expect(api.isShort.value).toBe(false)
  })

  it('only calls a card of mine in my hand a hand selection', () => {
    const { api } = makeTable()
    api.selectedId.value = 111 // on the battlefield
    expect(api.selectedHandCard.value).toBeNull()
    api.selectedId.value = 101
    expect(api.selectedHandCard.value?.id).toBe(101)
    api.clearSelection()
    expect(api.selectedHandCard.value).toBeNull()
  })

  it('plays without a position, so the server files the card into its row', () => {
    // The menu's "Play" and "Play face down" (and a double-click) send no x/y at all: the
    // engine picks the first free slot of the card's type row — a face-down one the creature
    // row — instead of piling every card on the board's centre.
    const { api, send } = makeTable()
    const card = api.store.card(101)!
    api.runMenuAction('play', card)
    expect(send).toHaveBeenLastCalledWith({
      type: 'move_card',
      card: 101,
      zone: 'battlefield',
      placement: null,
      x: null,
      y: null,
      face_down: null,
    })
    api.runMenuAction('play_face_down', card)
    expect(send).toHaveBeenLastCalledWith(
      expect.objectContaining({ type: 'move_card', x: null, y: null, face_down: true }),
    )
    // A point given (a drop) still rides through exactly.
    api.playCard(card, { x: 0.25, y: 0.75 })
    expect(send).toHaveBeenLastCalledWith(expect.objectContaining({ x: 0.25, y: 0.75 }))
  })

  it("takes control from the menu with no position, so it can't land on my own card", () => {
    // Both boards are filled by the same grid: their card's spot is a slot on my board too.
    const { api, send } = makeTable()
    const theirs = { ...api.store.card(111)!, controller: 2, owner: 2, x: 0.07, y: 0.15 }
    api.runMenuAction('take_control', theirs)
    expect(send).toHaveBeenLastCalledWith({ type: 'take_control', card: 111, x: null, y: null })
  })

  it('stands every verb down once the game is finished', () => {
    const { api, send } = makeTable(snapshot({ status: 'finished', winner: 1 }))
    api.draw(1)
    api.shuffle()
    api.untapAll()
    api.passTurn()
    api.tapCard(api.store.card(111)!)
    expect(send).not.toHaveBeenCalled()
    // Chat is not a table verb — a pod talks after the game.
    api.chat('gg')
    expect(send).toHaveBeenCalledWith({ type: 'chat', text: 'gg' })
  })

  /** Every verb a seat can reach, through the engine's own functions and its raw `send`. */
  function everyVerb(api: PlayTableApi) {
    const mine = api.store.card(111) ?? card(111, 'battlefield')
    api.draw(1)
    api.shuffle()
    api.untapAll()
    api.passTurn()
    api.searchLibrary()
    api.roll(20)
    api.flipCoin()
    api.tapCard(mine)
    api.moveCard(mine, 'graveyard')
    api.moveLibraryCard(5, 'hand')
    api.runMenuAction('take_control', { ...mine, controller: 2, owner: 2 })
    api.send({ type: 'life', delta: -1 })
    api.send({ type: 'concede' })
    // The trackers ride the same gate.
    api.cardCounter(mine, 'charge', 1)
    api.commanderCast(mine, 1)
    api.playerCounter('rad', 1)
    api.commanderDamage(2, 1)
    api.setDesignation('monarch', true)
    api.setSeatFlag('citys_blessing', true)
    api.setDayNight('night')
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'd' }))
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 's' }))
  }

  it('offers a spectator nothing to send — not even chat, which the socket refuses too', () => {
    const { api, send } = makeTable(
      snapshot({ viewer_seat: null, cards: [card(111, 'battlefield')] }),
    )
    expect(api.canAct.value).toBe(false)
    expect(api.canChat.value).toBe(false)
    everyVerb(api)
    api.chat('hello')
    api.send({ type: 'set_active', seat: 1 })
    expect(send).not.toHaveBeenCalled()
    expect(api.menuFor({ ...api.store.card(111)!, controller: 2 }, 'battlefield')).toEqual([
      expect.objectContaining({ id: 'view' }),
    ])
  })

  it('stands a conceded seat down from every verb but chat', () => {
    // `seat_out` is the engine's answer to all of these; chat is the one it still takes.
    const { api, send } = makeTable(
      snapshot({ seats: [seat({ id: 1, is_host: false, out: true })] }),
    )
    expect(api.canAct.value).toBe(false)
    everyVerb(api)
    api.send({ type: 'end_game', winner: null })
    expect(send).not.toHaveBeenCalled()
    api.chat('gg, I scoop')
    expect(send).toHaveBeenCalledWith({ type: 'chat', text: 'gg, I scoop' })
  })

  it('still lets a host who conceded run the table', () => {
    // Someone has to hand the turn on or end the game, and the engine lets the host do both
    // from out of it. Nothing else of the host's is live.
    const { api, send } = makeTable(
      snapshot({
        seats: [seat({ id: 1, is_host: true, out: true }), seat({ id: 2, seat_index: 1 })],
        turn: { number: 3, active_seat: 2, phase: 'main1' },
      }),
    )
    expect(api.canAct.value).toBe(false)
    expect(api.canHost.value).toBe(true)
    everyVerb(api)
    expect(send).not.toHaveBeenCalled()
    api.send({ type: 'set_active', seat: 2 })
    api.send({ type: 'end_game', winner: 2 })
    expect(send).toHaveBeenCalledWith({ type: 'set_active', seat: 2 })
    expect(send).toHaveBeenCalledWith({ type: 'end_game', winner: 2 })
  })

  it('stands down the moment a concede lands, mid-game', () => {
    // The whole sequence, not just a fixture: I can act, I concede, the patch marks me out
    // (and the engine moves the turn on), and from then on nothing but chat leaves.
    const { api, store, send } = makeTable(
      snapshot({ seats: [seat({ id: 1, is_host: false }), seat({ id: 2, seat_index: 1 })] }),
    )
    api.draw(1)
    expect(send).toHaveBeenLastCalledWith({ type: 'draw', n: 1 })
    api.send({ type: 'concede' })
    expect(send).toHaveBeenLastCalledWith({ type: 'concede' })
    store.handleMessage({
      type: 'patch',
      patch: {
        version: 2,
        status: 'playing',
        seats: [seat({ id: 1, is_host: false, out: true })],
        cards: [],
        removed: [],
        turn: { number: 2, active_seat: 2, phase: 'untap' },
        log: [],
        table: { monarch: null, initiative: null, day_night: null },
        winner: null,
      },
    })
    send.mockClear()
    everyVerb(api)
    expect(send).not.toHaveBeenCalled()
  })
})

describe('usePlayTable — counters and trackers', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
  })

  afterEach(() => {
    while (mounted.length) mounted.pop()?.unmount()
  })

  /** One of my cards in exile with a time counter, and my commander in the command zone. */
  function withPiles(over: Partial<PlaySnapshot> = {}): PlaySnapshot {
    const exiled: PlayCardView = { ...card(121, 'exile'), counters: { time: 2 } }
    const commander: PlayCardView = {
      ...card(131, 'command'),
      def: { ...card(131, 'command').def!, is_commander: true },
      commander_casts: 1,
    }
    return snapshot({
      seats: [seat({ id: 1, exile: [121], command: [131] })],
      cards: [card(101, 'hand'), card(111, 'battlefield'), exiled, commander],
      ...over,
    })
  }

  it('runs a menu sequence on an exile card: −1, −1 and the "−" is gone at zero', () => {
    const { api, store, send } = makeTable(withPiles())
    const exiled = () => api.store.card(121)!
    const down = () => api.menuFor(exiled(), 'exile').find((action) => action.id === 'counter_down')

    api.runMenuAction('counter_down', exiled(), down()!.counter)
    expect(send).toHaveBeenLastCalledWith({ type: 'counter', card: 121, name: 'time', delta: -1 })

    // The server answers; the next "−" reads the new count.
    store.handleMessage({
      type: 'patch',
      patch: {
        version: 2,
        status: 'playing',
        seats: [],
        cards: [{ ...exiled(), counters: { time: 1 } }],
        removed: [],
        turn: store.turn!,
        table: store.table,
        log: [],
        winner: null,
      },
    })
    api.runMenuAction('counter_down', exiled(), down()!.counter)
    expect(send).toHaveBeenLastCalledWith({ type: 'counter', card: 121, name: 'time', delta: -1 })

    store.handleMessage({
      type: 'patch',
      patch: {
        version: 3,
        status: 'playing',
        seats: [],
        cards: [{ ...exiled(), counters: {} }],
        removed: [],
        turn: store.turn!,
        table: store.table,
        log: [],
        winner: null,
      },
    })
    expect(down()).toBeUndefined()
    expect(send).toHaveBeenCalledTimes(2)
  })

  it('records and undoes a commander cast with the exact payload', () => {
    const { api, send } = makeTable(withPiles())
    const commander = api.store.card(131)!
    const ids = api.menuFor(commander, 'command').map((action) => action.id)
    expect(ids).toEqual(expect.arrayContaining(['commander_cast', 'commander_uncast']))

    api.runMenuAction('commander_cast', commander)
    expect(send).toHaveBeenLastCalledWith({ type: 'commander_cast', card: 131, delta: 1 })
    api.runMenuAction('commander_uncast', commander)
    expect(send).toHaveBeenLastCalledWith({ type: 'commander_cast', card: 131, delta: -1 })
  })

  it('offers a spectator nothing to change on any card', () => {
    const { api } = makeTable(withPiles({ viewer_seat: null }))
    for (const id of [121, 131]) {
      const card = api.store.card(id)!
      const actions = api.menuFor(card, card.zone).map((action) => action.id)
      expect(actions).toEqual(['view'])
    }
    expect(api.canAct.value).toBe(false)
  })

  it('sends the tracker verbs only while my seat is still in the game', () => {
    const { api, send } = makeTable()
    api.setDesignation('monarch', true)
    api.setSeatFlag('citys_blessing', true)
    api.setDayNight('night')
    api.setDayNight(null)
    api.playerCounter('rad', 1)
    const mine = card(111, 'battlefield')
    api.cardCounter(mine, 'charge', 1)
    api.commanderCast(mine, 1)
    api.commanderDamage(2, 1)
    expect(send.mock.calls.map(([action]) => action)).toEqual([
      { type: 'set_designation', designation: 'monarch', held: true },
      { type: 'set_seat_flag', flag: 'citys_blessing', on: true },
      { type: 'set_day_night', value: 'night' },
      { type: 'set_day_night', value: null },
      { type: 'player_counter', name: 'rad', delta: 1 },
      { type: 'counter', card: 111, name: 'charge', delta: 1 },
      { type: 'commander_cast', card: 111, delta: 1 },
      { type: 'commander_damage', from_seat: 2, delta: 1 },
    ])

    // A seat that is out: the engine would refuse every one of them, so none is sent.
    setActivePinia(createPinia())
    const out = makeTable(snapshot({ seats: [seat({ id: 1, out: true })] }))
    expect(out.api.canAct.value).toBe(false)
    out.api.setDesignation('monarch', true)
    out.api.setSeatFlag('citys_blessing', true)
    out.api.setDayNight('day')
    out.api.playerCounter('rad', 1)
    out.api.cardCounter(mine, 'charge', 1)
    out.api.commanderCast(mine, 1)
    out.api.commanderDamage(2, 1)
    expect(out.send).not.toHaveBeenCalled()
  })
})
