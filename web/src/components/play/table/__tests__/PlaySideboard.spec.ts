import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import { defineComponent, h, nextTick } from 'vue'
import { mount } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import PlayTable from '../PlayTable.vue'
import PlayLobbySeat from '../../PlayLobbySeat.vue'
import { usePlayTable } from '@/composables/usePlayTable'
import { usePlayRoomStore } from '@/stores/playRoom'
import type { PlayMenuActionId } from '@/lib/playTable'
import type { SocketLike } from '@/lib/playSocket'
import type {
  PlayAction,
  PlayCardDef,
  PlayCardView,
  PlayPatch,
  PlaySeatSnapshot,
  PlaySeatView,
  PlaySnapshot,
  PlayZone,
} from '@/lib/api/play'

// The sideboard and the companion, end to end on the client.
//
// Nothing here mocks `store.send`: the store is connected to a fake socket, so every click is
// read back as the exact frame that would go over the wire, and every "what the server said
// next" is the patch the engine sends (the sideboard ids for my seat only, a count for
// everyone else, a card that went into someone else's sideboard as `removed`). The last bug in
// this area hid between two steps that were each tested alone, so the flows here are several
// steps long, through the real store, with the screen checked after each.

const MINE = 1
const THEIRS = 2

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

  /** The table actions sent so far, in order (not the hello/ping frames). */
  actions(): PlayAction[] {
    return this.sent
      .map((raw) => JSON.parse(raw) as { type: string; action?: PlayAction })
      .filter((frame) => frame.type === 'action')
      .map((frame) => frame.action!)
  }

  moves(): PlayAction[] {
    return this.actions().filter((action) => action.type === 'move_card')
  }
}

function def(name: string, overrides: Partial<PlayCardDef> = {}): PlayCardDef {
  return {
    card_id: `id-${name.toLowerCase().replace(/\s+/g, '-')}`,
    game: 'mtg',
    name,
    faces: [
      {
        name,
        mana_cost: '{1}',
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
    ...overrides,
  }
}

function view(
  id: number,
  zone: PlayZone,
  seat: number,
  cardDef: PlayCardDef | null,
  overrides: Partial<PlayCardView> = {},
): PlayCardView {
  return {
    id,
    def: cardDef,
    owner: seat,
    controller: seat,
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

function seat(overrides: Partial<PlaySeatSnapshot> & { id: number }): PlaySeatSnapshot {
  return {
    seat_index: 0,
    name: 'Ana',
    is_host: false,
    is_assistant: false,
    deck_name: null,
    life: 20,
    counters: {},
    commander_damage: {},
    out: false,
    flags: [],
    connected: true,
    library_count: 53,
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

const LURRUS = def('Lurrus', { is_companion: true })
const JEGANTHA = def('Jegantha', { is_companion: true })

/** My seat as the server sends it to me: my sideboard's ids, in order. */
function mine(overrides: Partial<PlaySeatSnapshot> = {}): PlaySeatSnapshot {
  return seat({
    id: MINE,
    seat_index: 0,
    name: 'Ana',
    is_host: true,
    hand_count: 1,
    hand: [101],
    battlefield: [111, 112, 113],
    command: [131],
    sideboard_count: 2,
    sideboard: [301, 302],
    ...overrides,
  })
}

/** Their seat as the server sends it to me: a count, never an id. */
function theirs(overrides: Partial<PlaySeatSnapshot> = {}): PlaySeatSnapshot {
  return seat({
    id: THEIRS,
    seat_index: 1,
    name: 'Bo',
    hand_count: 7,
    graveyard: [221],
    command: [231],
    sideboard_count: 15,
    sideboard: [],
    ...overrides,
  })
}

function snapshot(overrides: Partial<PlaySnapshot> = {}): PlaySnapshot {
  return {
    version: 1,
    status: 'playing',
    format: 'constructed',
    starting_life: 20,
    viewer_seat: MINE,
    seats: [mine(), theirs()],
    cards: [
      view(101, 'hand', MINE, def('Sol Ring')),
      view(111, 'battlefield', MINE, def('Llanowar Elves'), { x: 0.3, y: 0.4 }),
      view(112, 'battlefield', MINE, def('Treasure', { is_token: true }), { x: 0.5, y: 0.4 }),
      // Borrowed: I control it, Bo owns it — it may never go into my sideboard.
      view(113, 'battlefield', MINE, def('Birds of Paradise'), {
        owner: THEIRS,
        x: 0.7,
        y: 0.4,
      }),
      view(131, 'command', MINE, LURRUS),
      view(301, 'sideboard', MINE, def('Pyroblast')),
      view(302, 'sideboard', MINE, def('Duress')),
      view(221, 'graveyard', THEIRS, def('Opt')),
      view(231, 'command', THEIRS, JEGANTHA),
    ],
    turn: { number: 2, active_seat: MINE, phase: 'main1' },
    table: { monarch: null, initiative: null, day_night: null },
    log: [],
    winner: null,
    ...overrides,
  }
}

function patch(over: Partial<PlayPatch> & { version: number }): PlayPatch {
  return {
    status: 'playing',
    seats: [],
    cards: [],
    removed: [],
    turn: { number: 2, active_seat: MINE, phase: 'main1' },
    table: { monarch: null, initiative: null, day_night: null },
    log: [],
    winner: null,
    ...over,
  }
}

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
let socket: FakeSocket

/** A store connected to a fake socket, holding `state` as its first snapshot. */
function connectedStore(state: PlaySnapshot) {
  const store = usePlayRoomStore()
  socket = new FakeSocket()
  store.useSocketFactory(() => socket)
  store.connect('mtg', 'ABC234', 'seat-token')
  store.handleMessage({ type: 'snapshot', snapshot: state })
  return store
}

const plugins = { global: { plugins: [[VueQueryPlugin, { queryClient: new QueryClient() }]] } }

function mountTable(state: PlaySnapshot = snapshot()) {
  const store = connectedStore(state)
  // `as never`: the plugin tuple's typing is narrower than mount's options accept.
  const wrapper = mount(PlayTable, plugins as never)
  mounted.push(wrapper)
  return { wrapper, store }
}

/** The table engine alone, for running menu entries without a context menu to open. */
function mountEngine(state: PlaySnapshot = snapshot()) {
  const store = connectedStore(state)
  let table: ReturnType<typeof usePlayTable> | undefined
  const Host = defineComponent({
    setup() {
      table = usePlayTable()
      return () => h('div')
    },
  })
  mounted.push(mount(Host, plugins as never))
  return { store, table: table! }
}

function pointer(target: EventTarget, type: string, x: number, y: number) {
  const event = new Event(type, { bubbles: true })
  Object.assign(event, { button: 0, clientX: x, clientY: y, pointerId: 1 })
  target.dispatchEvent(event)
}

/** The open dialog (the zone viewer portals to the body). */
function dialog(): HTMLElement | null {
  return document.body.querySelector('[role="dialog"]')
}

function dialogCards(): string[] {
  return [...(dialog()?.querySelectorAll('[data-play-card]') ?? [])].map(
    (el) => el.getAttribute('aria-label') ?? '',
  )
}

function dialogButtons(label: string): HTMLElement[] {
  return [...(dialog()?.querySelectorAll('button') ?? [])].filter(
    (button) => button.textContent?.trim() === label,
  ) as HTMLElement[]
}

async function settle() {
  await nextTick()
  await nextTick()
}

function sideboardPile(wrapper: ReturnType<typeof mount>) {
  return wrapper.find('[aria-label="Your zones"] [data-play-drop="sideboard"]')
}

async function openSideboard(wrapper: ReturnType<typeof mount>) {
  await sideboardPile(wrapper).trigger('click')
  await settle()
}

function handCards(wrapper: ReturnType<typeof mount>): string[] {
  return wrapper
    .findAll('[data-play-drop="hand"] [data-play-card]')
    .map((el) => el.attributes('aria-label') ?? '')
}

/** Drag the card labelled `label` and let go over the sideboard pile. */
async function dropOnSideboard(wrapper: ReturnType<typeof mount>, label: string) {
  const pile = sideboardPile(wrapper).element
  Object.defineProperty(document, 'elementFromPoint', {
    configurable: true,
    value: () => pile,
  })
  const card = wrapper.find(`[data-play-card][aria-label="${label}"]`)
  pointer(card.element, 'pointerdown', 10, 10)
  pointer(window, 'pointermove', 200, 200)
  pointer(window, 'pointerup', 200, 200)
  await settle()
}

beforeEach(() => {
  setActivePinia(createPinia())
})

afterEach(() => {
  while (mounted.length) mounted.pop()?.unmount()
  Reflect.deleteProperty(window, 'matchMedia')
  Reflect.deleteProperty(document, 'elementFromPoint')
  document.body.innerHTML = ''
})

describe('my sideboard on the rail', () => {
  it('shows a pile with its count after the other zones, and opens it in the viewer', async () => {
    const { wrapper } = mountTable()
    const rail = wrapper.find('aside[aria-label="Your zones"]')
    const drops = [...rail.element.querySelectorAll('[data-play-drop]')].map(
      (el) => (el as HTMLElement).dataset.playDrop,
    )
    expect(drops).toEqual(['command', 'library', 'graveyard', 'exile', 'sideboard'])
    const pile = sideboardPile(wrapper)
    expect(pile.attributes('aria-label')).toBe('Sideboard, 2 cards')
    // A hidden zone: no card face on the tile.
    expect(pile.find('[data-play-card]').exists()).toBe(false)

    await openSideboard(wrapper)
    expect(dialog()?.textContent).toContain('Your sideboard')
    expect(dialog()?.textContent).toContain('Only you can see them.')
    expect(dialogCards()).toEqual(['Pyroblast', 'Duress'])
  })

  it('has no pile while the sideboard is empty', () => {
    const { wrapper } = mountTable(
      snapshot({ seats: [mine({ sideboard_count: 0, sideboard: [] }), theirs()] }),
    )
    expect(sideboardPile(wrapper).exists()).toBe(false)
  })

  it.each([
    ['Hand', { zone: 'hand' }],
    ['Play', { zone: 'battlefield' }],
  ] as const)('sends the exact move for the viewer’s "%s" button', async (label, want) => {
    const { wrapper } = mountTable()
    await openSideboard(wrapper)
    dialogButtons(label)[0]!.click()
    await settle()
    expect(socket.moves()).toEqual([
      {
        type: 'move_card',
        card: 301,
        zone: want.zone,
        placement: null,
        x: null,
        y: null,
        face_down: null,
      },
    ])
  })
})

describe('the moves a sideboard card offers', () => {
  const expected: [PlayMenuActionId, Partial<PlayAction>][] = [
    ['play', { zone: 'battlefield', placement: null, face_down: null }],
    ['play_face_down', { zone: 'battlefield', placement: null, face_down: true }],
    ['to_hand', { zone: 'hand', placement: null }],
    ['to_library_top', { zone: 'library', placement: 'top' }],
    ['to_library_bottom', { zone: 'library', placement: 'bottom' }],
    ['to_graveyard', { zone: 'graveyard', placement: 'top' }],
    ['to_exile', { zone: 'exile', placement: 'top' }],
  ]

  it('offers exactly these outside Commander, each sending its exact move_card', () => {
    const { store, table } = mountEngine()
    const card = store.card(301)!
    const offered = table.menuFor(card, 'sideboard').map((action) => action.id)
    // "Into library, N-th from top…" sits after the bottom (it prompts, so it isn't run here).
    const ids = expected.map(([id]) => id)
    const nth = ids.indexOf('to_library_bottom') + 1
    expect(offered).toEqual([...ids.slice(0, nth), 'to_library_nth', ...ids.slice(nth), 'view'])
    for (const [id] of expected) table.runMenuAction(id, card)
    expect(socket.moves()).toEqual(
      expected.map(([, want]) => ({
        type: 'move_card',
        card: 301,
        x: null,
        y: null,
        face_down: null,
        placement: null,
        ...want,
      })),
    )
  })

  it('adds the command zone in Commander', () => {
    const { store, table } = mountEngine(snapshot({ format: 'commander' }))
    const card = store.card(301)!
    expect(table.menuFor(card, 'sideboard').map((a) => a.id)).toContain('to_command')
    table.runMenuAction('to_command', card)
    expect(socket.moves()).toEqual([
      {
        type: 'move_card',
        card: 301,
        zone: 'command',
        placement: null,
        x: null,
        y: null,
        face_down: null,
      },
    ])
  })

  it('puts an owned card back with "To sideboard", but never a token or a borrowed card', () => {
    const { store, table } = mountEngine()
    const offers = (id: number, zone: PlayZone) =>
      table.menuFor(store.card(id)!, zone).some((action) => action.id === 'to_sideboard')
    expect(offers(101, 'hand')).toBe(true)
    expect(offers(111, 'battlefield')).toBe(true)
    expect(offers(131, 'command')).toBe(true)
    expect(offers(112, 'battlefield')).toBe(false)
    expect(offers(113, 'battlefield')).toBe(false)
    table.runMenuAction('to_sideboard', store.card(111)!)
    expect(socket.moves()).toEqual([
      {
        type: 'move_card',
        card: 111,
        zone: 'sideboard',
        placement: null,
        x: null,
        y: null,
        face_down: null,
      },
    ])
  })
})

describe('dropping onto the sideboard pile', () => {
  it('moves a card I own into the sideboard', async () => {
    const { wrapper } = mountTable()
    await dropOnSideboard(wrapper, 'Sol Ring')
    expect(socket.moves()).toEqual([
      {
        type: 'move_card',
        card: 101,
        zone: 'sideboard',
        placement: 'top',
        x: null,
        y: null,
        face_down: null,
      },
    ])
  })

  it('refuses a token or a borrowed card — the engine would', async () => {
    const { wrapper } = mountTable()
    await dropOnSideboard(wrapper, 'Treasure')
    await dropOnSideboard(wrapper, 'Birds of Paradise')
    expect(socket.moves()).toEqual([])
  })
})

describe('the sideboard once my seat is out, or for a spectator', () => {
  // A seat that conceded keeps its rail to look at, but every verb goes flat (`canAct`), the
  // way the library's menu, the viewer's buttons and every card menu do — the engine would
  // answer `seat_out`. A spectator has no rail and no sideboard of its own at all.

  /** My seat, conceded, as the patch that marks me out would leave it. */
  const out = () => snapshot({ seats: [mine({ out: true }), theirs()] })

  it('still shows the pile and opens it, but offers no move out of it', async () => {
    const { wrapper } = mountTable(out())
    expect(sideboardPile(wrapper).attributes('aria-label')).toBe('Sideboard, 2 cards')
    await openSideboard(wrapper)
    expect(dialogCards()).toEqual(['Pyroblast', 'Duress'])
    for (const label of ['Play', 'Hand']) {
      const buttons = dialogButtons(label)
      expect(buttons).toHaveLength(2)
      expect(buttons.every((b) => (b as HTMLButtonElement).disabled)).toBe(true)
      buttons[0]!.click()
    }
    await settle()
    expect(socket.moves()).toEqual([])
  })

  it('leaves only "View larger" on a sideboard card, and no "To sideboard" anywhere', () => {
    const { store, table } = mountEngine(out())
    expect(table.menuFor(store.card(301)!, 'sideboard').map((a) => a.id)).toEqual(['view'])
    for (const [id, zone] of [
      [101, 'hand'],
      [111, 'battlefield'],
      [131, 'command'],
    ] as const) {
      expect(table.menuFor(store.card(id)!, zone).map((a) => a.id)).toEqual(['view'])
    }
    table.runMenuAction('to_sideboard', store.card(111)!)
    table.runMenuAction('to_hand', store.card(301)!)
    table.runMenuAction('play', store.card(301)!)
    table.moveCard(store.card(101)!, 'sideboard')
    expect(socket.actions()).toEqual([])
  })

  it('sends nothing for a card dropped on the pile', async () => {
    const { wrapper } = mountTable(out())
    await dropOnSideboard(wrapper, 'Sol Ring')
    await dropOnSideboard(wrapper, 'Llanowar Elves')
    expect(socket.actions().filter((a) => a.type !== 'set_position')).toEqual([])
    expect(socket.moves()).toEqual([])
  })

  it('stands the sideboard down the moment a concede lands, mid-game', async () => {
    const { wrapper, store } = mountTable()
    await dropOnSideboard(wrapper, 'Sol Ring')
    expect(socket.moves()).toHaveLength(1)
    store.handleMessage({
      type: 'patch',
      patch: patch({
        version: 2,
        seats: [mine({ out: true })],
        turn: { number: 2, active_seat: THEIRS, phase: 'untap' },
      }),
    })
    await settle()
    await dropOnSideboard(wrapper, 'Sol Ring')
    await openSideboard(wrapper)
    dialogButtons('Hand')[0]!.click()
    dialogButtons('Play')[0]!.click()
    await settle()
    expect(socket.moves()).toHaveLength(1)
  })

  it('gives a spectator no way to send a card into a sideboard', () => {
    const { store, table } = mountEngine(
      snapshot({
        viewer_seat: null,
        seats: [mine({ hand: null, sideboard: [] }), theirs()],
        cards: snapshot().cards.filter((card) => card.zone !== 'sideboard' && card.zone !== 'hand'),
      }),
    )
    expect(table.menuFor(store.card(111)!, 'battlefield').map((a) => a.id)).toEqual(['view'])
    table.runMenuAction('to_sideboard', store.card(111)!)
    table.moveCard(store.card(111)!, 'sideboard')
    expect(socket.actions()).toEqual([])
  })
})

describe('other seats and the companion', () => {
  it("shows an opponent's sideboard as a count, never a card or a button", () => {
    const { wrapper, store } = mountTable()
    const board = wrapper.find('[aria-label="Bo, 20 life"]')
    const count = board.find('[data-play-sideboard-count]')
    expect(count.text()).toBe('Sideboard 15')
    expect(count.element.tagName).toBe('SPAN')
    expect(store.cardsIn(THEIRS, 'sideboard')).toEqual([])
  })

  it('hides the count for an opponent with no sideboard', () => {
    const { wrapper } = mountTable(snapshot({ seats: [mine(), theirs({ sideboard_count: 0 })] }))
    expect(wrapper.find('[data-play-sideboard-count]').exists()).toBe(false)
  })

  it('labels the companion in every command zone, as a companion and not a commander', () => {
    const { wrapper } = mountTable()
    const rail = wrapper.find('aside[aria-label="Your zones"]')
    const myCompanion = rail.find('[data-play-card][aria-label="Lurrus, companion"]')
    expect(myCompanion.exists()).toBe(true)
    expect(myCompanion.find('[data-play-companion]').text()).toBe('Companion')
    const board = wrapper.find('[aria-label="Bo, 20 life"]')
    expect(board.find('[aria-label="Jegantha, companion"] [data-play-companion]').exists()).toBe(
      true,
    )
    // No commander-damage tracker appears for a companion outside Commander.
    expect(wrapper.text()).not.toContain('Commander damage')
  })

  it('gives a spectator counts for every seat and no rail to look into', () => {
    const { wrapper } = mountTable(
      snapshot({
        viewer_seat: null,
        seats: [mine({ hand: null, sideboard: [] }), theirs()],
        cards: snapshot().cards.filter((card) => card.zone !== 'sideboard' && card.zone !== 'hand'),
      }),
    )
    expect(wrapper.find('[aria-label="Your zones"]').exists()).toBe(false)
    const counts = wrapper.findAll('[data-play-sideboard-count]').map((el) => el.text())
    expect(counts).toEqual(['Sideboard 2', 'Sideboard 15'])
  })
})

describe('on a phone', () => {
  beforeEach(() => {
    stubMatchMedia((query) => query.includes('max-width') || query.includes('coarse'))
  })

  it('adds the sideboard as a fifth tile, widening the row rather than wrapping it', async () => {
    const { wrapper } = mountTable()
    const rail = wrapper.find('[aria-label="Your zones"]')
    expect(rail.classes()).toContain('grid-cols-5')
    const drops = [...rail.element.querySelectorAll('[data-play-drop]')].map(
      (el) => (el as HTMLElement).dataset.playDrop,
    )
    expect(drops).toEqual(['command', 'library', 'graveyard', 'exile', 'sideboard'])
    // Five across leaves no room for a thumb beside each zone's name, so the tiles drop them.
    expect(rail.find('[data-play-drop="graveyard"] .aspect-\\[61\\/85\\]').exists()).toBe(false)
    await openSideboard(wrapper)
    expect(dialogCards()).toEqual(['Pyroblast', 'Duress'])
  })

  it('keeps four across when there is no command zone to show', () => {
    const { wrapper } = mountTable(
      snapshot({
        seats: [mine({ command: [] }), theirs()],
        cards: snapshot().cards.filter((card) => card.id !== 131),
      }),
    )
    const rail = wrapper.find('[aria-label="Your zones"]')
    expect(rail.classes()).toContain('grid-cols-4')
    expect(rail.find('[data-play-drop="graveyard"] .aspect-\\[61\\/85\\]').exists()).toBe(true)
  })

  it("puts an opponent's sideboard count on their chip", () => {
    const { wrapper } = mountTable()
    const chip = wrapper.find('[aria-label="Bo, 20 life, sideboard 15 — open their board"]')
    expect(chip.exists()).toBe(true)
    expect(chip.text()).toContain('SB')
    expect(chip.text()).toContain('15')
  })
})

describe('a sideboard round trip through the store', () => {
  it('follows sideboard → hand, then hand → sideboard, on the rail, the viewer and the hand', async () => {
    const { wrapper, store } = mountTable()
    expect(handCards(wrapper)).toEqual(['Sol Ring'])

    // 1. A Wish: Pyroblast from the sideboard to hand, through the viewer's button.
    await openSideboard(wrapper)
    dialogButtons('Hand')[0]!.click()
    await settle()
    expect(socket.moves().slice(-1)[0]).toMatchObject({
      type: 'move_card',
      card: 301,
      zone: 'hand',
    })
    // The server's answer: my seat with the shorter sideboard, the card now in hand.
    store.handleMessage({
      type: 'patch',
      patch: patch({
        version: 2,
        seats: [mine({ hand: [101, 301], hand_count: 2, sideboard: [302], sideboard_count: 1 })],
        cards: [view(301, 'hand', MINE, def('Pyroblast'))],
      }),
    })
    await settle()
    expect(sideboardPile(wrapper).attributes('aria-label')).toBe('Sideboard, 1 card')
    expect(handCards(wrapper)).toEqual(['Sol Ring', 'Pyroblast'])
    await openSideboard(wrapper)
    expect(dialogCards()).toEqual(['Duress'])
    dialogButtons('Done')[0]!.click()
    await settle()

    // 2. Sol Ring from hand back into the sideboard, dragged onto the pile.
    await dropOnSideboard(wrapper, 'Sol Ring')
    expect(socket.moves().slice(-1)[0]).toMatchObject({ card: 101, zone: 'sideboard' })
    store.handleMessage({
      type: 'patch',
      patch: patch({
        version: 3,
        seats: [mine({ hand: [301], hand_count: 1, sideboard: [302, 101], sideboard_count: 2 })],
        cards: [view(101, 'sideboard', MINE, def('Sol Ring'))],
      }),
    })
    await settle()
    expect(sideboardPile(wrapper).attributes('aria-label')).toBe('Sideboard, 2 cards')
    expect(handCards(wrapper)).toEqual(['Pyroblast'])
    await openSideboard(wrapper)
    expect(dialogCards()).toEqual(['Duress', 'Sol Ring'])
    expect(store.version).toBe(3)
  })

  it('brings the pile back once a card returns to an emptied sideboard', async () => {
    const { wrapper, store } = mountTable(
      snapshot({ seats: [mine({ sideboard: [], sideboard_count: 0 }), theirs()] }),
    )
    expect(sideboardPile(wrapper).exists()).toBe(false)
    store.handleMessage({
      type: 'patch',
      patch: patch({
        version: 2,
        seats: [mine({ hand: [], hand_count: 0, sideboard: [101], sideboard_count: 1 })],
        cards: [view(101, 'sideboard', MINE, def('Sol Ring'))],
      }),
    })
    await settle()
    expect(sideboardPile(wrapper).attributes('aria-label')).toBe('Sideboard, 1 card')
    expect(handCards(wrapper)).toEqual([])
  })

  it("drops an opponent's card that went into their sideboard, leaving only the count", async () => {
    const { wrapper, store } = mountTable()
    const board = () => wrapper.find('[aria-label="Bo, 20 life"]')
    expect(board().text()).toContain('Graveyard 1')
    expect(store.card(221)).toBeDefined()
    // What I am sent when Bo moves Opt from their graveyard to their sideboard: the card is
    // `removed` (I may no longer know where it is) and the count goes up.
    store.handleMessage({
      type: 'patch',
      patch: patch({
        version: 2,
        seats: [theirs({ graveyard: [], sideboard_count: 16 })],
        removed: [221],
      }),
    })
    await settle()
    expect(store.card(221)).toBeUndefined()
    expect(board().text()).toContain('Graveyard 0')
    expect(board().find('[data-play-sideboard-count]').text()).toBe('Sideboard 16')
    expect(store.cardsIn(THEIRS, 'sideboard')).toEqual([])
  })
})

describe('the lobby seat', () => {
  function lobbySeat(over: Partial<PlaySeatView> = {}): PlaySeatView {
    return {
      id: 1,
      seat_index: 0,
      display_name: 'Ana',
      is_host: true,
      is_user: true,
      is_assistant: false,
      ready: true,
      connected: true,
      deck_source: 'text',
      deck_name: 'Pasted list',
      deck_card_count: 60,
      commanders: [],
      sideboard_count: 15,
      companions: ['Lurrus of the Dream-Den'],
      ...over,
    }
  }

  it('shows the deck and its sideboard as "60 + 15", and names the companion', () => {
    const wrapper = mount(PlayLobbySeat, { props: { seat: lobbySeat(), isMe: true } })
    const line = wrapper.text().replace(/\s+/g, ' ')
    // On screen "60 + 15"; the screen-reader text says which number is which.
    expect(line).toContain('Pasted list · 60 cards + 15 sideboard')
    const visible = wrapper
      .findAll('p')
      .map((p) => {
        const clone = p.element.cloneNode(true) as HTMLElement
        clone.querySelectorAll('.sr-only').forEach((el) => el.remove())
        return clone.textContent?.replace(/\s+/g, ' ').trim()
      })
      .join('|')
    expect(visible).toContain('Pasted list · 60 + 15')
    expect(line).toContain('Companion: Lurrus of the Dream-Den')
  })

  it('keeps the plain count without a sideboard or companion', () => {
    const wrapper = mount(PlayLobbySeat, {
      props: { seat: lobbySeat({ sideboard_count: 0, companions: [] }), isMe: false },
    })
    expect(wrapper.text().replace(/\s+/g, ' ')).toContain('Pasted list · 60 cards')
    expect(wrapper.text()).not.toContain('Companion')
  })
})

describe('a refused move into the sideboard', () => {
  it("surfaces a `not_sideboardable` refusal through the table's refusal banner", async () => {
    // The client never invites one (`canSideboard`), but a stale table can still send one —
    // the card changed hands under the drag, say. It shows like every other refusal.
    const { wrapper, store } = mountTable()
    await dropOnSideboard(wrapper, 'Sol Ring')
    store.handleMessage({
      type: 'error',
      id: 1,
      code: 'not_sideboardable',
      message: 'only a card you own goes into your sideboard',
    })
    await settle()
    const banner = document.body.querySelector('[data-play-error]')
    expect(banner?.textContent).toContain('only a card you own goes into your sideboard')
  })
})
