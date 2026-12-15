import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { mount } from '@vue/test-utils'
import { nextTick } from 'vue'
import { createPinia, setActivePinia } from 'pinia'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import PlayTable from '../PlayTable.vue'
import PlayCardMenu from '../PlayCardMenu.vue'
import PlayTableMenu from '../PlayTableMenu.vue'
import PlayHandActionBar from '../PlayHandActionBar.vue'
import PlayOpponentStrip from '../PlayOpponentStrip.vue'
import { PLAY_ERROR_TTL_MS, usePlayRoomStore } from '@/stores/playRoom'
import type {
  PlayCardDef,
  PlayCardView,
  PlayPatch,
  PlaySeatSnapshot,
  PlaySnapshot,
  PlayZone,
} from '@/lib/api/play'

// The table, mounted against a fixture snapshot — the same shape the socket delivers.
//
// The backend isn't runnable yet, so the contract *is* the test: `handleMessage` folds a
// `snapshot` frame into the store exactly as a live server would, and everything asserted here
// is a rule that has to survive the wiring — most of all the privacy one, that an opponent's
// board shows counts and backs rather than cards.

function def(name: string, overrides: Partial<PlayCardDef> = {}): PlayCardDef {
  return {
    card_id: `id-${name.toLowerCase().replace(/\s+/g, '-')}`,
    game: 'mtg',
    name,
    faces: [
      {
        name,
        mana_cost: '{1}',
        type_line: 'Artifact',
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
    counters: {},
    x: 0.5,
    y: 0.5,
    attached_to: null,
    power_toughness: null,
    shown_to: [],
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
    life: 40,
    counters: {},
    commander_damage: {},
    out: false,
    flags: [],
    connected: true,
    library_count: 92,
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

const MINE = 1
const THEIRS = 2

function snapshot(overrides: Partial<PlaySnapshot> = {}): PlaySnapshot {
  return {
    version: 1,
    status: 'playing',
    format: 'commander',
    starting_life: 40,
    viewer_seat: MINE,
    seats: [
      seat({
        id: MINE,
        seat_index: 0,
        name: 'Ana',
        is_host: true,
        hand_count: 2,
        hand: [101, 102],
        battlefield: [111],
        graveyard: [121],
        command: [131],
      }),
      seat({
        id: THEIRS,
        seat_index: 1,
        name: 'Bo',
        life: 37,
        hand_count: 5,
        library_count: 88,
        battlefield: [211, 212],
        counters: { poison: 3 },
      }),
    ],
    cards: [
      view(101, 'hand', MINE, def('Sol Ring')),
      view(102, 'hand', MINE, def('Swords to Plowshares')),
      view(111, 'battlefield', MINE, def('Llanowar Elves'), { x: 0.3, y: 0.4 }),
      view(121, 'graveyard', MINE, def('Lightning Bolt')),
      view(131, 'command', MINE, def('Atraxa', { is_commander: true })),
      view(211, 'battlefield', THEIRS, def('Birds of Paradise'), { x: 0.2, y: 0.2 }),
      // Their face-down permanent: the server sends the *existence* and nothing else.
      view(212, 'battlefield', THEIRS, null, { face_down: true, x: 0.7, y: 0.6 }),
    ],
    turn: { number: 3, active_seat: THEIRS, phase: 'main1' },
    // The server narrates the whole sentence for an action (`logLine` only punctuates chat),
    // so the fixture carries the subject the way the wire does.
    log: [
      { id: 1, at: '2026-01-01T00:00:00Z', kind: 'action', seat: THEIRS, text: 'Bo drew a card' },
      { id: 2, at: '2026-01-01T00:00:01Z', kind: 'chat', seat: MINE, text: 'nice' },
    ],
    table: { monarch: null, initiative: null, day_night: null },
    winner: null,
    ...overrides,
  }
}

/**
 * jsdom has no media engine, so the table's layout queries answer `false` and every test here
 * gets the desktop arrangement — except the ones that stub this to put it on a phone.
 */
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

/** Put the next mount on a 390px phone with a finger driving it. */
const PHONE = (query: string) => query.includes('max-width') || query.includes('coarse')

/** Every table mounted in a test, so each one is torn down before the next pinia. */
const mounted: { unmount: () => void }[] = []

function mountTable(state: PlaySnapshot = snapshot()) {
  const store = usePlayRoomStore()
  store.game = 'mtg'
  store.code = 'ABC123'
  store.handleMessage({ type: 'snapshot', snapshot: state })
  const send = vi.spyOn(store, 'send').mockReturnValue(1)
  const wrapper = mount(PlayTable, {
    global: { plugins: [[VueQueryPlugin, { queryClient: new QueryClient() }]] },
  })
  mounted.push(wrapper)
  return { wrapper, store, send }
}

/**
 * Dispatch a pointer gesture by hand: `trigger` builds a real `MouseEvent`, whose `button` is
 * read-only, and a press with no `button: 0` is not a left-click as far as the drag machine is
 * concerned.
 */
function pointer(target: EventTarget, type: string, x: number, y: number) {
  const event = new Event(type, { bubbles: true })
  Object.assign(event, { button: 0, clientX: x, clientY: y, pointerId: 1 })
  target.dispatchEvent(event)
}

/** Every card button on the table, by the accessible name a screen reader would read. */
function cardLabels(wrapper: ReturnType<typeof mount>): string[] {
  return wrapper
    .findAll('[data-play-card]')
    .map((el) => el.attributes('aria-label') ?? '')
    .filter(Boolean)
}

/** A `ResizeObserver` jsdom doesn't have, whose callback a test can fire by hand. */
class FakeResizeObserver {
  static instances: FakeResizeObserver[] = []
  observed: Element[] = []

  constructor(readonly callback: () => void) {
    FakeResizeObserver.instances.push(this)
  }

  observe(el: Element) {
    this.observed.push(el)
  }

  unobserve(el: Element) {
    this.observed = this.observed.filter((entry) => entry !== el)
  }

  disconnect() {
    this.observed = []
  }
}

describe('PlayTable', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
    FakeResizeObserver.instances = []
  })

  afterEach(() => {
    // The table holds window-level listeners (the drag machine, the shortcuts) and portals;
    // leaving one mounted would let it react to the next test's store.
    while (mounted.length) mounted.pop()?.unmount()
    vi.unstubAllGlobals()
    document.body.innerHTML = ''
  })

  it('marks a disconnected player, but never an assistant seat (it holds no socket)', () => {
    const base = snapshot()
    const away = snapshot({
      seats: base.seats.map((s) => (s.id === THEIRS ? { ...s, connected: false } : s)),
    })
    const human = mountTable(away).wrapper.find('[aria-label="Bo, 37 life"]')
    expect(human.find('[aria-label="Disconnected"]').exists()).toBe(true)
    while (mounted.length) mounted.pop()?.unmount()
    setActivePinia(createPinia())

    const bot = snapshot({
      seats: base.seats.map((s) =>
        s.id === THEIRS ? { ...s, connected: false, is_assistant: true } : s,
      ),
    })
    const board = mountTable(bot).wrapper.find('[aria-label="Bo, 37 life"]')
    expect(board.find('[aria-label="AI assistant"]').exists()).toBe(true)
    expect(board.find('[aria-label="Disconnected"]').exists()).toBe(false)
  })

  it('renders my own hand as cards', () => {
    const { wrapper } = mountTable()
    const labels = cardLabels(wrapper)
    expect(labels).toContain('Sol Ring')
    expect(labels).toContain('Swords to Plowshares')
  })

  it("shows an opponent's hand and library as counts, never as cards", () => {
    const { wrapper } = mountTable()
    const board = wrapper.find('[aria-label="Bo, 37 life"]')
    expect(board.exists()).toBe(true)
    expect(board.text()).toContain('Hand 5')
    expect(board.text()).toContain('Library 88')
    expect(board.text()).toContain('3 poison')
    // Their hand cards have no ids in the snapshot at all, so there is nothing to render.
    expect(board.findAll('[data-play-card]')).toHaveLength(2)
  })

  it("shows every one of an opponent's counters and designations, and the table state", () => {
    const base = snapshot()
    const { wrapper } = mountTable(
      snapshot({
        seats: base.seats.map((s) =>
          s.id === THEIRS
            ? { ...s, counters: { poison: 3, rad: 4 }, flags: ['citys_blessing' as const] }
            : s,
        ),
        table: { monarch: THEIRS, initiative: null, day_night: 'day' },
      }),
    )
    const board = wrapper.find('[aria-label="Bo, 37 life"]')
    const chips = board.findAll('[role="listitem"]').map((chip) => chip.attributes('aria-label'))
    expect(chips).toEqual(['Poison: 3', 'Monarch', "City's blessing", 'Rad: 4'])
    // Table-wide, on the turn bar, for everyone.
    expect(wrapper.find('[data-play-indicator="monarch"]').attributes('aria-label')).toBe(
      'Monarch: Bo',
    )
    expect(wrapper.find('[data-play-indicator="day_night"]').exists()).toBe(true)
  })

  it("renders an opponent's face-down permanent as a back with no name", () => {
    const { wrapper } = mountTable()
    const labels = cardLabels(wrapper)
    expect(labels).toContain('Face-down card, face down')
    const back = wrapper.find('[aria-label="Face-down card, face down"]')
    expect(back.find('img').exists()).toBe(false)
    expect(back.text()).toContain('TCGLense')
  })

  it('taps a battlefield card on a press that did not travel', async () => {
    const { wrapper, send } = mountTable()
    const card = wrapper.find('[aria-label="Llanowar Elves"]')
    expect(card.exists()).toBe(true)
    pointer(card.element, 'pointerdown', 40, 40)
    pointer(window, 'pointerup', 40, 40)
    expect(send).toHaveBeenCalledWith({ type: 'tap', card: 111, tapped: true })
  })

  it('does not let me pass a turn that is not mine', () => {
    const { wrapper } = mountTable()
    const pass = wrapper.findAll('button').find((b) => b.text().includes('Pass turn'))
    expect(pass?.attributes('disabled')).toBeDefined()
  })

  it('passes the turn once it comes round', async () => {
    const { wrapper, send } = mountTable(
      snapshot({ turn: { number: 4, active_seat: MINE, phase: 'untap' } }),
    )
    const pass = wrapper.findAll('button').find((b) => b.text().includes('Pass turn'))
    expect(pass?.attributes('disabled')).toBeUndefined()
    await pass?.trigger('click')
    expect(send).toHaveBeenCalledWith({ type: 'pass_turn' })
  })

  it('offers each card the actions its zone and owner allow', () => {
    const { wrapper } = mountTable()
    const menus = wrapper.findAllComponents(PlayCardMenu)
    const byCard = new Map(
      menus.map((menu) => [
        (menu.props('card') as PlayCardView).id,
        (menu.vm as unknown as { actions: { id: string }[] }).actions.map((a) => a.id),
      ]),
    )

    // My permanent: the full battlefield vocabulary.
    expect(byCard.get(111)).toEqual(expect.arrayContaining(['tap', 'plus_one', 'to_graveyard']))
    // My hand: playing and revealing, never tapping.
    expect(byCard.get(101)).toEqual(expect.arrayContaining(['play', 'reveal']))
    expect(byCard.get(101)).not.toContain('tap')
    // Their permanent: the reaches across the table, and a closer look.
    expect(byCard.get(211)).toEqual(['take_control', 'clone', 'view'])
    // Their face-down permanent: no def in my view, so nothing to copy.
    expect(byCard.get(212)).toEqual(['take_control', 'view'])
  })

  it('reads the log with the seat that did it, and chat as speech', () => {
    const { wrapper } = mountTable()
    expect(wrapper.text()).toContain('Bo drew a card')
    // Chat is the half the client punctuates, so it proves `logLine` is actually in the path.
    expect(wrapper.text()).toContain('Ana: nice')
  })

  it('keeps all four of my zones on the rail, in reach and in order', () => {
    // A regression with teeth: the rail used to stack four full-size card boxes, which pushed
    // the exile's label and the entire command zone below the fold of its own scroller at
    // 1440×900 — with nothing on screen to say they existed. Command leads because in
    // Commander it is the pile you touch most.
    const { wrapper } = mountTable()
    const rail = wrapper.find('aside[aria-label="Your zones"]')
    expect(rail.exists()).toBe(true)
    const drops = [...rail.element.querySelectorAll('[data-play-drop]')].map(
      (el) => (el as HTMLElement).dataset.playDrop,
    )
    expect(drops).toEqual(['command', 'library', 'graveyard', 'exile'])

    // A pile spends height on a picture only where the picture is the information: the
    // graveyard's top card is "what just died", and a library has nothing to show by
    // definition — giving it a card box is what cost the rail its fourth zone.
    const pile = (zone: string) => rail.element.querySelector(`[data-play-drop="${zone}"]`)!
    expect(pile('graveyard').querySelector('[data-play-card]')?.getAttribute('aria-label')).toBe(
      'Lightning Bolt',
    )
    expect(pile('library').querySelector('[data-play-card]')).toBeNull()
    expect(pile('command').querySelector('[data-play-card]')?.getAttribute('aria-label')).toBe(
      'Atraxa',
    )
  })

  it('announces the game being over', () => {
    const { wrapper } = mountTable(snapshot({ status: 'finished', winner: THEIRS }))
    expect(wrapper.text()).toContain('Game over — Bo won')
  })

  it('confirms before conceding, and only then sends it', async () => {
    const { wrapper, send } = mountTable()
    const menu = wrapper.findComponent(PlayTableMenu)
    expect((menu.vm as unknown as { items: { id: string }[] }).items.map((i) => i.id)).toContain(
      'concede',
    )

    // Choosing the entry opens the confirm and sends nothing — scooping has no undo.
    ;(menu.vm as unknown as { select: (id: string) => void }).select('concede')
    await wrapper.vm.$nextTick()
    expect(send).not.toHaveBeenCalledWith({ type: 'concede' })

    // The dialog portals to the body, so it is found there rather than in the wrapper.
    const confirm = document.body.querySelector('[data-play-confirm="concede"]')
    expect(confirm).not.toBeNull()
    confirm?.dispatchEvent(new Event('click', { bubbles: true }))
    expect(send).toHaveBeenCalledWith({ type: 'concede' })
  })

  it("keeps the host's game-ending verbs out of everyone else's menu", () => {
    // Seat 1 hosts in the default fixture, so the host sees all three...
    const host = mountTable()
    const hostItems = (
      host.wrapper.findComponent(PlayTableMenu).vm as unknown as { items: { id: string }[] }
    ).items.map((item) => item.id)
    expect(hostItems).toEqual(['concede', 'end_game', 'set_active'])
  })

  it('offers a non-host only the verb that is theirs to use', () => {
    // ...and a guest sees only their own scoop: the engine answers `HostOnly` to the rest.
    const guest = mountTable(
      snapshot({
        viewer_seat: THEIRS,
        seats: [
          seat({ id: MINE, seat_index: 0, name: 'Ana', is_host: true }),
          seat({ id: THEIRS, seat_index: 1, name: 'Bo' }),
        ],
        cards: [],
      }),
    )
    const items = (
      guest.wrapper.findComponent(PlayTableMenu).vm as unknown as { items: { id: string }[] }
    ).items.map((item) => item.id)
    expect(items).toEqual(['concede'])
    expect(items).not.toContain('end_game')
    expect(items).not.toContain('set_active')
  })

  it('stands the table verbs down once the game is finished, but not the chat', async () => {
    const { wrapper, send } = mountTable(snapshot({ status: 'finished', winner: THEIRS }))
    const button = (text: string) => wrapper.findAll('button').find((b) => b.text().includes(text))
    expect(button('Draw')?.attributes('disabled')).toBeDefined()
    expect(button('Pass turn')?.attributes('disabled')).toBeDefined()
    expect(wrapper.find('[aria-label="Gain a life"]').attributes('disabled')).toBeDefined()

    // And a press that slips past the disabled chrome is refused by the engine as well —
    // the gate is in one place, not only on the buttons.
    const card = wrapper.find('[aria-label="Llanowar Elves"]')
    pointer(card.element, 'pointerdown', 40, 40)
    pointer(window, 'pointerup', 40, 40)
    expect(send).not.toHaveBeenCalledWith({ type: 'tap', card: 111, tapped: true })

    // Chat, though, is exactly what a pod does in the minute after a game ends.
    const input = wrapper.find('input[aria-label="Chat message"]')
    expect(input.exists()).toBe(true)
    await input.setValue('gg')
    input.element.closest('form')?.dispatchEvent(new Event('submit', { bubbles: true }))
    expect(send).toHaveBeenCalledWith({ type: 'chat', text: 'gg' })
  })

  it('re-fans the hand when its own box resizes, not just the window', async () => {
    vi.stubGlobal('ResizeObserver', FakeResizeObserver)
    const { wrapper } = mountTable()

    const hand = wrapper.find('[data-play-drop="hand"]')
    const observer = FakeResizeObserver.instances[FakeResizeObserver.instances.length - 1]
    // Almost nothing that changes this row's width resizes the window: opening the log
    // panel, an opponent strip gaining a row, a phone keyboard appearing. Watching `resize`
    // alone left the hand fanned for a width it no longer had.
    expect(observer?.observed).toContain(hand.element)

    const row = () => wrapper.find('[data-play-drop="hand"] > div:last-child')
    const before = row().attributes('style')
    Object.defineProperty(hand.element, 'clientWidth', { value: 640, configurable: true })
    observer?.callback()
    await wrapper.vm.$nextTick()

    expect(row().attributes('style')).not.toBe(before)
  })

  it('renders the card preview outside the table, above a dialog', async () => {
    const { wrapper } = mountTable()

    await wrapper.find('[aria-label="Sol Ring"]').trigger('pointerenter')

    const preview = document.body.querySelector('[data-play-preview]')
    expect(preview).not.toBeNull()
    // "View larger" is reachable from inside the zone viewer, and a dialog portals to the
    // body at `z-50`. A preview rendered in place is trapped in the table's own `z-50`
    // stacking context, which puts the picture *behind* the dialog it was opened from.
    expect(wrapper.element.contains(preview)).toBe(false)
    expect(preview?.className).toContain('z-[60]')
  })

  it('leaves navigation to the view it is mounted in', async () => {
    const { wrapper } = mountTable()
    await wrapper.find('[aria-label="Leave the table"]').trigger('click')
    expect(wrapper.emitted('leave')).toHaveLength(1)
  })
})

describe('PlayTable on a phone', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
    stubMatchMedia(PHONE)
  })

  afterEach(() => {
    while (mounted.length) mounted.pop()?.unmount()
    Reflect.deleteProperty(window, 'matchMedia')
  })

  it('lays the zone rail out as a row of four tiles, still droppable', () => {
    // Same four zones, same drop targets, turned ninety degrees so the battlefield keeps the
    // width: at 390px the vertical rail was costing the board a quarter of the screen.
    const { wrapper } = mountTable()
    const rail = wrapper.find('[aria-label="Your zones"]')
    expect(rail.exists()).toBe(true)
    const drops = [...rail.element.querySelectorAll('[data-play-drop]')].map(
      (el) => (el as HTMLElement).dataset.playDrop,
    )
    expect(drops).toEqual(['command', 'library', 'graveyard', 'exile'])
    // It is the row, not the desktop column.
    expect(rail.element.tagName).toBe('DIV')
    expect(rail.classes()).toContain('grid-cols-4')
  })

  it('shows opponents as a one-line strip of chips, not as boards', () => {
    const { wrapper } = mountTable()
    expect(wrapper.findComponent(PlayOpponentStrip).exists()).toBe(true)
    const chip = wrapper.find('[aria-label="Bo, 37 life — open their board"]')
    expect(chip.exists()).toBe(true)
    // Counts, never cards: their hand and library have no ids in the snapshot to render.
    expect(chip.text()).toContain('5')
    expect(chip.text()).toContain('88')
    // The chip carries a commander thumb and a face-down count, and nothing else of theirs.
    expect(chip.findAll('[data-play-card]').length).toBeLessThanOrEqual(1)
    // Their full board is not on screen until the chip is tapped.
    expect(wrapper.find('[aria-label="Bo, 37 life"]').exists()).toBe(false)
  })

  it("carries an opponent's counters on their strip chip, folded past three", () => {
    const base = snapshot()
    const { wrapper } = mountTable(
      snapshot({
        seats: base.seats.map((s) =>
          s.id === THEIRS ? { ...s, counters: { poison: 3, rad: 4, energy: 1, storm: 2 } } : s,
        ),
      }),
    )
    const chip = wrapper.find('[aria-label="Bo, 37 life — open their board"]')
    expect(chip.findAll('[role="listitem"]')).toHaveLength(3)
    expect(chip.find('[data-play-markers-more]').text()).toBe('+2')
    // A button's contents aren't read past its name, so every marker describes it.
    expect(chip.attributes('aria-description')).toBe('Poison: 3, Energy: 1, Rad: 4, Storm: 2')
  })

  it('opens the log as a bottom sheet that the log panel fills', async () => {
    // A side drawer on a phone is a narrow column the thumb reaches across the whole board;
    // a bottom sheet is where a phone keeps a conversation. Inside it the panel is the whole
    // body — no collapse toggle of its own, the sheet's close is the way out.
    const { wrapper } = mountTable()
    await wrapper.get('button[aria-label="Open the log"]').trigger('click')
    await nextTick()
    await nextTick()
    const sheet = document.querySelector('[data-play-log-sheet]')
    expect(sheet).not.toBeNull()
    expect(sheet?.className).toContain('bottom-0')
    expect(sheet?.className).not.toContain('right-0')
    expect(sheet?.querySelector('button[aria-label="Hide the log"]')).toBeNull()
    expect(sheet?.querySelector('input[aria-label="Chat message"]')).not.toBeNull()
  })

  it('shows no offline mark on an assistant seat in the strip', () => {
    const base = snapshot()
    const withSeat = (over: Partial<PlaySeatSnapshot>) =>
      snapshot({ seats: base.seats.map((s) => (s.id === THEIRS ? { ...s, ...over } : s)) })
    const label = '[aria-label="Bo, 37 life — open their board"]'
    const offline = 'svg[class*="wifi-off"]'
    const human = mountTable(withSeat({ connected: false })).wrapper.find(label)
    expect(human.find(offline).exists()).toBe(true)
    while (mounted.length) mounted.pop()?.unmount()
    setActivePinia(createPinia())
    const bot = mountTable(withSeat({ connected: false, is_assistant: true })).wrapper.find(label)
    expect(bot.find('[aria-label="AI assistant"]').exists()).toBe(true)
    expect(bot.find(offline).exists()).toBe(false)
  })

  it('keeps the desktop opponent boards off the phone entirely', () => {
    const { wrapper } = mountTable()
    expect(wrapper.findAll('[aria-label="Opponents"]')).toHaveLength(1)
  })
})

describe('PlayTable hand selection', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
  })

  afterEach(() => {
    while (mounted.length) mounted.pop()?.unmount()
    Reflect.deleteProperty(window, 'matchMedia')
  })

  it('shows no action bar until a hand card is tapped', () => {
    const { wrapper } = mountTable()
    expect(wrapper.findComponent(PlayHandActionBar).find('[role="group"]').exists()).toBe(false)
  })

  it('opens an action bar on a tap and plays from it', async () => {
    // The phone has no hover to reveal an affordance and no right-click; a tap has to lead
    // somewhere on its own, and double-tap is not a thing a first-time player guesses at.
    const { wrapper, send } = mountTable()
    const card = wrapper.find('[aria-label="Sol Ring"]')
    pointer(card.element, 'pointerdown', 10, 10)
    pointer(window, 'pointerup', 10, 10)
    await wrapper.vm.$nextTick()

    const bar = wrapper.find('[aria-label="Actions for Sol Ring"]')
    expect(bar.exists()).toBe(true)
    // A tap must not have played it — only selected it.
    expect(send).not.toHaveBeenCalledWith(expect.objectContaining({ type: 'move_card' }))

    const play = bar.findAll('button').find((b) => b.text() === 'Play')
    await play?.trigger('click')
    expect(send).toHaveBeenCalledWith({
      type: 'move_card',
      card: 101,
      zone: 'battlefield',
      placement: null,
      // No position: the server files it into the row for its type.
      x: null,
      y: null,
      face_down: null,
    })
    // ...and the bar stands down once it has been used.
    await wrapper.vm.$nextTick()
    expect(wrapper.find('[aria-label="Actions for Sol Ring"]').exists()).toBe(false)
  })

  it('never previews a card the finger merely passed over', async () => {
    const { wrapper } = mountTable()
    const card = wrapper.find('[aria-label="Sol Ring"]')
    const enter = new Event('pointerenter', { bubbles: false })
    Object.assign(enter, { pointerType: 'touch', clientX: 10, clientY: 10 })
    card.element.dispatchEvent(enter)
    await wrapper.vm.$nextTick()
    // The preview is a fixed overlay; on touch it must never appear at all.
    expect(wrapper.find('[role="dialog"]').exists()).toBe(false)
  })
})

/** Open a card's context menu the way a right-click does; reka portals it to the body. */
async function openMenu(el: Element) {
  el.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true }))
  await nextTick()
  await nextTick()
}

/** The open menu's entries, by the text they show. */
function menuItems(): string[] {
  return [...document.body.querySelectorAll('[role="menuitem"]')].map(
    (el) => el.textContent?.trim() ?? '',
  )
}

/** Choose one entry of the open menu, as a click on it does. */
async function choose(label: string) {
  const item = [...document.body.querySelectorAll<HTMLElement>('[role="menuitem"]')].find(
    (el) => el.textContent?.trim() === label,
  )
  expect(item, `menu entry "${label}" in ${JSON.stringify(menuItems())}`).toBeDefined()
  item!.click()
  await nextTick()
  await nextTick()
}

/** A dialog button (dialogs portal to the body), by its text. */
function bodyButton(text: string): HTMLElement | undefined {
  return [...document.body.querySelectorAll<HTMLElement>('button')].find(
    (b) => b.textContent?.trim() === text,
  )
}

const THIRD = 3

/** A modal double-faced card: two faces, a picture each. */
const VALKI = def('Valki, God of Lies', {
  faces: [
    { ...def('x').faces[0]!, name: 'Valki, God of Lies', type_line: 'Legendary Creature' },
    { ...def('x').faces[0]!, name: 'Tibalt, Cosmic Impostor', type_line: 'Planeswalker' },
  ],
  back_image: true,
})

/** A split card: two faces on one picture. */
const FIRE_ICE = def('Fire // Ice', {
  faces: [
    { ...def('x').faces[0]!, name: 'Fire', type_line: 'Instant' },
    { ...def('x').faces[0]!, name: 'Ice', type_line: 'Instant' },
  ],
})

describe('PlayTable card menus: copy, give control, play a back face', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
  })

  afterEach(() => {
    while (mounted.length) mounted.pop()?.unmount()
    document.body.innerHTML = ''
  })

  it('copies my own permanent and gives it to the one other seat, from its menu', async () => {
    const { wrapper, send } = mountTable()
    await openMenu(wrapper.get('[aria-label="Llanowar Elves"]').element)
    expect(menuItems()).toEqual(expect.arrayContaining(['Make a token copy', 'Give control to Bo']))
    expect(menuItems()).not.toContain('Take control')
    await choose('Make a token copy')
    expect(send).toHaveBeenLastCalledWith({ type: 'clone_card', card: 111 })

    await openMenu(wrapper.get('[aria-label="Llanowar Elves"]').element)
    await choose('Give control to Bo')
    expect(send).toHaveBeenLastCalledWith({ type: 'give_control', card: 111, to: THEIRS })
  })

  it("copies an opponent's permanent from their board, but never their face-down one", async () => {
    const { wrapper, send } = mountTable()
    const board = wrapper.get('[aria-label="Bo, 37 life"]')
    await openMenu(board.get('[aria-label="Birds of Paradise"]').element)
    expect(menuItems()).toEqual(['Take control', 'Make a token copy', 'View larger'])
    await choose('Make a token copy')
    expect(send).toHaveBeenLastCalledWith({ type: 'clone_card', card: 211 })

    await openMenu(board.get('[aria-label="Face-down card, face down"]').element)
    expect(menuItems()).toEqual(['Take control', 'View larger'])
  })

  it("copies a card out of an opponent's graveyard in the zone viewer", async () => {
    const base = snapshot()
    const { wrapper, send } = mountTable(
      snapshot({
        seats: base.seats.map((s) => (s.id === THEIRS ? { ...s, graveyard: [221] } : s)),
        cards: [...base.cards, view(221, 'graveyard', THEIRS, def('Grave Titan'))],
      }),
    )
    const board = wrapper.get('[aria-label="Bo, 37 life"]')
    await board
      .findAll('button')
      .find((b) => b.text().startsWith('Graveyard'))!
      .trigger('click')
    await nextTick()
    await nextTick()
    const dialog = document.body.querySelector('[role="dialog"]')!
    expect(dialog.textContent).toContain("Bo's graveyard")

    // Its context menu says it in the table's words…
    await openMenu(dialog.querySelector('[aria-label="Grave Titan"]')!)
    expect(menuItems()).toEqual(['Make a token copy', 'View larger'])
    await choose('Make a token copy')
    expect(send).toHaveBeenLastCalledWith({ type: 'clone_card', card: 221 })
    send.mockClear()

    // …and a finger gets a button for it, with no long press.
    const copy = bodyButton('Copy')
    expect(copy).toBeDefined()
    copy!.click()
    expect(send).toHaveBeenCalledWith({ type: 'clone_card', card: 221 })
  })

  it('picks the receiver in a dialog when more than one seat could take it', async () => {
    const base = snapshot()
    const { wrapper, send } = mountTable(
      snapshot({
        seats: [
          ...base.seats,
          seat({ id: THIRD, seat_index: 2, name: 'Cy' }),
          seat({ id: 4, seat_index: 3, name: 'Di', out: true }),
        ],
      }),
    )
    await openMenu(wrapper.get('[aria-label="Llanowar Elves"]').element)
    expect(menuItems()).not.toContain('Give control to Bo')
    await choose('Give control to…')
    const picks = [...document.body.querySelectorAll<HTMLElement>('[data-play-give-to]')]
    // Every other seat still in the game — never me, never the seat that is out.
    expect(picks.map((b) => b.textContent?.trim())).toEqual(['Bo', 'Cy'])
    picks[1]!.click()
    await nextTick()
    expect(send).toHaveBeenLastCalledWith({ type: 'give_control', card: 111, to: THIRD })
    await nextTick()
    expect(document.body.querySelector('[data-play-give-to]')).toBeNull()
  })

  /** The Elves (111) change hands by a patch, the seats' battlefields with them. */
  function moveElves(store: ReturnType<typeof usePlayRoomStore>, to: number) {
    const from = to === MINE ? THEIRS : MINE
    const giver = store.seatById(from)!
    const taker = store.seatById(to)!
    store.handleMessage({
      type: 'patch',
      patch: {
        version: store.version + 1,
        status: 'playing',
        seats: [
          { ...giver, battlefield: giver.battlefield.filter((id) => id !== 111) },
          { ...taker, battlefield: [...taker.battlefield, 111] },
        ],
        cards: [{ ...store.card(111)!, controller: to }],
        removed: [],
        turn: store.turn!,
        table: { monarch: null, initiative: null, day_night: null },
        log: [],
        winner: null,
      },
    })
  }

  // A picker whose card stops being mine to act on (taken by another seat while it was open)
  // closes — and stays closed: it must not pop open uninvited when the card comes back.
  it('closes the give-control picker for good when the card is taken from me', async () => {
    const base = snapshot()
    const { wrapper, store } = mountTable(
      snapshot({ seats: [...base.seats, seat({ id: THIRD, seat_index: 2, name: 'Cy' })] }),
    )
    await openMenu(wrapper.get('[aria-label="Llanowar Elves"]').element)
    await choose('Give control to…')
    expect(document.body.querySelector('[data-play-give-to]')).not.toBeNull()

    moveElves(store, THEIRS)
    await nextTick()
    await nextTick()
    expect(document.body.querySelector('[data-play-give-to]')).toBeNull()

    moveElves(store, MINE)
    await nextTick()
    await nextTick()
    expect(document.body.querySelector('[data-play-give-to]')).toBeNull()
  })

  it('closes the attach picker for good when the card is taken from me', async () => {
    const { wrapper, store, send } = mountTable()
    await openMenu(wrapper.get('[aria-label="Llanowar Elves"]').element)
    await choose('Attach to…')
    const title = () =>
      [...document.body.querySelectorAll('[role="dialog"]')].some((d) =>
        d.textContent?.includes('Attach Llanowar Elves'),
      )
    expect(title()).toBe(true)

    // The engine answers `attach` only for a card I control on the battlefield.
    moveElves(store, THEIRS)
    await nextTick()
    await nextTick()
    expect(title()).toBe(false)

    moveElves(store, MINE)
    await nextTick()
    await nextTick()
    expect(title()).toBe(false)
    expect(send).not.toHaveBeenCalledWith(expect.objectContaining({ type: 'attach' }))
  })

  it('plays a double-faced card from hand as its back face, with no position', async () => {
    const base = snapshot()
    const { wrapper, send } = mountTable(
      snapshot({ cards: base.cards.map((c) => (c.id === 101 ? { ...c, def: VALKI } : c)) }),
    )
    await openMenu(wrapper.get('[aria-label="Valki, God of Lies"]').element)
    expect(menuItems()).toContain('Transform')
    await choose('Play as Tibalt, Cosmic Impostor')
    expect(send).toHaveBeenLastCalledWith({
      type: 'move_card',
      card: 101,
      zone: 'battlefield',
      placement: null,
      x: null,
      y: null,
      face_down: null,
      face: 1,
    })
  })

  it('keeps the back face in the hand bar\'s "more" list, off its three quick buttons', async () => {
    const base = snapshot()
    const { wrapper } = mountTable(
      snapshot({ cards: base.cards.map((c) => (c.id === 101 ? { ...c, def: VALKI } : c)) }),
    )
    const card = wrapper.get('[aria-label="Valki, God of Lies"]')
    pointer(card.element, 'pointerdown', 10, 10)
    pointer(window, 'pointerup', 10, 10)
    await nextTick()
    const bar = wrapper.findComponent(PlayHandActionBar)
    const more = (bar.vm as unknown as { more: { id: string; label: string }[] }).more
    expect(more.find((a) => a.id === 'play_back_face')?.label).toBe(
      'Play as Tibalt, Cosmic Impostor',
    )
    expect(bar.findAll('button').map((b) => b.text())).not.toContain(
      'Play as Tibalt, Cosmic Impostor',
    )
  })

  it('offers no back face for a split card, and calls its toggle what it is', async () => {
    const base = snapshot()
    const { wrapper } = mountTable(
      snapshot({ cards: base.cards.map((c) => (c.id === 101 ? { ...c, def: FIRE_ICE } : c)) }),
    )
    await openMenu(wrapper.get('[aria-label="Fire"]').element)
    expect(menuItems()).toContain('Play')
    expect(menuItems()).toContain('Switch half')
    expect(menuItems()).not.toContain('Transform')
    expect(menuItems().some((label) => label.startsWith('Play as'))).toBe(false)
  })

  it('offers a spectator nothing but a closer look', async () => {
    const { wrapper } = mountTable(snapshot({ viewer_seat: null }))
    const board = wrapper.findAll('article').find((a) => a.text().includes('Bo'))!
    await openMenu(board.get('[aria-label="Birds of Paradise"]').element)
    expect(menuItems()).toEqual(['View larger'])
  })
})

describe('PlayTable across patches: a copy and a change of control, in sequence', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
  })

  afterEach(() => {
    while (mounted.length) mounted.pop()?.unmount()
    document.body.innerHTML = ''
  })

  /** A patch the way the socket delivers one, one version on from the store's. */
  function applyPatch(
    store: ReturnType<typeof usePlayRoomStore>,
    seats: PlaySeatSnapshot[],
    cards: PlayCardView[],
  ) {
    store.handleMessage({
      type: 'patch',
      patch: {
        version: store.version + 1,
        status: 'playing',
        seats,
        cards,
        removed: [],
        turn: store.turn!,
        table: { monarch: null, initiative: null, day_night: null },
        log: [],
        winner: null,
      },
    })
  }

  it('a copy is my own permanent; a card I gave away is theirs to me', async () => {
    const { wrapper, store, send } = mountTable()
    const mine = () => store.seatById(MINE)!
    const theirs = () => store.seatById(THEIRS)!

    // 1. Copy their Birds: the server answers with a token on *my* battlefield.
    const board = () => wrapper.get('[aria-label="Bo, 37 life"]')
    await openMenu(board().get('[aria-label="Birds of Paradise"]').element)
    await choose('Make a token copy')
    expect(send).toHaveBeenLastCalledWith({ type: 'clone_card', card: 211 })
    const birds = store.card(211)!
    applyPatch(
      store,
      [{ ...mine(), battlefield: [...mine().battlefield, 300] }],
      [view(300, 'battlefield', MINE, { ...birds.def!, is_token: true }, { x: 0.1, y: 0.1 })],
    )
    await nextTick()

    // The copy sits on my board and has my permanent's whole menu — a token's moves off the
    // battlefield marked destructive, because it stops existing.
    const myBoard = wrapper.get('[aria-label="Battlefield"][data-play-drop="battlefield"]')
    const copy = myBoard.get('[aria-label="Birds of Paradise"]')
    await openMenu(copy.element)
    expect(menuItems()).toEqual(
      expect.arrayContaining(['Tap', 'Make a token copy', 'Give control to Bo', 'To graveyard']),
    )
    expect(menuItems()).not.toContain('Take control')
    const bin = [...document.body.querySelectorAll('[role="menuitem"]')].find(
      (el) => el.textContent?.trim() === 'To graveyard',
    )
    expect(bin?.getAttribute('data-variant')).toBe('destructive')
    await choose('Tap')
    expect(send).toHaveBeenLastCalledWith({ type: 'tap', card: 300, tapped: true })

    // 2. Give my Elves to Bo: the patch moves it onto their board, under their control.
    await openMenu(myBoard.get('[aria-label="Llanowar Elves"]').element)
    await choose('Give control to Bo')
    expect(send).toHaveBeenLastCalledWith({ type: 'give_control', card: 111, to: THEIRS })
    const elves = store.card(111)!
    applyPatch(
      store,
      [
        { ...mine(), battlefield: mine().battlefield.filter((id) => id !== 111) },
        { ...theirs(), battlefield: [...theirs().battlefield, 111] },
      ],
      [{ ...elves, controller: THEIRS, x: 0.4, y: 0.1 }],
    )
    await nextTick()

    expect(myBoard.find('[aria-label="Llanowar Elves"]').exists()).toBe(false)
    const given = board().get('[aria-label="Llanowar Elves"]')
    // Still mine by ownership, theirs by control: the opponent-card menu now.
    await openMenu(given.element)
    expect(menuItems()).toEqual(['Take control', 'Make a token copy', 'View larger'])
    await choose('Take control')
    expect(send).toHaveBeenLastCalledWith({ type: 'take_control', card: 111, x: null, y: null })
  })
})

/** A patch as the server sends it: only the fields a test cares about differ. */
function patch(version: number, over: Partial<PlayPatch> = {}): PlayPatch {
  return {
    version,
    status: 'playing',
    seats: [],
    cards: [],
    removed: [],
    turn: { number: 3, active_seat: THEIRS, phase: 'main1' },
    log: [],
    table: { monarch: null, initiative: null, day_night: null },
    winner: null,
    ...over,
  }
}

type MenuVm = {
  items: { id: string; enabled: boolean }[]
  select: (id: string) => void
  activeCandidates: { id: number }[]
}

describe('PlayTable after a concede', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
  })

  afterEach(() => {
    while (mounted.length) mounted.pop()?.unmount()
    document.body.innerHTML = ''
  })

  it('leaves an out host the table verbs, and only the seats still in the game', async () => {
    // Three seats, my turn. I concede; the engine marks me out and moves the turn on.
    const base = snapshot()
    const third = seat({ id: 3, seat_index: 2, name: 'Cy' })
    const { wrapper, store, send } = mountTable(
      snapshot({
        seats: [...base.seats, third],
        turn: { number: 3, active_seat: MINE, phase: 'main1' },
      }),
    )
    const menu = () => wrapper.findComponent(PlayTableMenu).vm as unknown as MenuVm
    menu().select('concede')
    await nextTick()
    document.body
      .querySelector('[data-play-confirm="concede"]')
      ?.dispatchEvent(new Event('click', { bubbles: true }))
    expect(send).toHaveBeenLastCalledWith({ type: 'concede' })

    const me = store.seatById(MINE)!
    store.handleMessage({
      type: 'patch',
      patch: patch(2, {
        seats: [{ ...me, out: true }],
        turn: { number: 3, active_seat: THEIRS, phase: 'untap' },
      }),
    })
    await nextTick()

    // Nothing to concede twice; ending the game and moving the turn are still mine to do.
    expect(menu().items.map((i) => [i.id, i.enabled])).toEqual([
      ['end_game', true],
      ['set_active', true],
    ])
    // The turn is not offered back to a seat that is out — the engine refuses it.
    expect(menu().activeCandidates.map((s) => s.id)).toEqual([THEIRS, 3])
    menu().select('set_active')
    await nextTick()
    const picks = [...document.body.querySelectorAll('[data-play-active-seat]')].map((el) =>
      Number((el as HTMLElement).dataset.playActiveSeat),
    )
    expect(picks).toEqual([THEIRS, 3])
    document.body
      .querySelector('[data-play-active-seat="3"]')
      ?.dispatchEvent(new Event('click', { bubbles: true }))
    expect(send).toHaveBeenLastCalledWith({ type: 'set_active', seat: 3 })

    // And every other verb is flat: pass, draw, life — the engine answers `seat_out`.
    const button = (text: string) => wrapper.findAll('button').find((b) => b.text().includes(text))
    expect(button('Pass turn')?.attributes('disabled')).toBeDefined()
    expect(button('Draw')?.attributes('disabled')).toBeDefined()
    expect(wrapper.find('[aria-label="Gain a life"]').attributes('disabled')).toBeDefined()
    // ...but not the chat: a seat that scooped still talks.
    expect(wrapper.find('input[aria-label="Chat message"]').exists()).toBe(true)

    menu().select('end_game')
    await nextTick()
    document.body
      .querySelector('[data-play-confirm="end-game"]')
      ?.dispatchEvent(new Event('click', { bubbles: true }))
    expect(send).toHaveBeenLastCalledWith({ type: 'end_game', winner: null })
  })

  it('offers a guest who conceded nothing from the menu', () => {
    const { wrapper } = mountTable(
      snapshot({
        viewer_seat: THEIRS,
        seats: [
          seat({ id: MINE, seat_index: 0, name: 'Ana', is_host: true }),
          seat({ id: THEIRS, seat_index: 1, name: 'Bo', out: true }),
        ],
        cards: [],
      }),
    )
    const menu = wrapper.findComponent(PlayTableMenu).vm as unknown as MenuVm
    expect(menu.items).toEqual([])
  })
})

describe('PlayTable for a spectator', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
  })

  afterEach(() => {
    while (mounted.length) mounted.pop()?.unmount()
    document.body.innerHTML = ''
  })

  it('offers no verb, no take-control and no chat box — the socket refuses them all', async () => {
    const { wrapper, send } = mountTable(snapshot({ viewer_seat: null }))
    const button = (text: string) => wrapper.findAll('button').find((b) => b.text().includes(text))
    expect(button('Draw')?.attributes('disabled')).toBeDefined()
    expect(button('Untap all')?.attributes('disabled')).toBeDefined()
    expect(button('Shuffle')?.attributes('disabled')).toBeDefined()
    expect(button('Token')?.attributes('disabled')).toBeDefined()
    expect(
      wrapper.find('[aria-label="Roll or pick at random"]').attributes('disabled'),
    ).toBeDefined()

    // A board you watch offers a closer look at a card, never "take control".
    const menus = wrapper.findAllComponents(PlayCardMenu)
    for (const menu of menus) {
      const ids = (menu.vm as unknown as { actions: { id: string }[] }).actions.map((a) => a.id)
      expect(ids.filter((id) => id !== 'view')).toEqual([])
    }

    // The keyboard is just as inert.
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'd' }))
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'u' }))
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 's' }))
    expect(send).not.toHaveBeenCalled()

    expect(wrapper.find('input[aria-label="Chat message"]').exists()).toBe(false)
    expect(wrapper.text()).toContain('Spectators can read the log but not chat.')
  })
})

describe('PlayTable refusals', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
    vi.useFakeTimers()
  })

  afterEach(() => {
    while (mounted.length) mounted.pop()?.unmount()
    vi.useRealTimers()
    Reflect.deleteProperty(window, 'matchMedia')
    document.body.innerHTML = ''
  })

  const banner = () => document.body.querySelector('[data-play-error]')
  const region = () => document.body.querySelector('[data-play-error-region]')

  it('shows a refusal above an open dialog, then clears it on its own', async () => {
    const { store, wrapper } = mountTable()
    // The library search is up — the place the most refusals come from.
    store.handleMessage({
      type: 'peek',
      peek: { kind: 'search_library', cards: [view(901, 'library', MINE, def('Island'))] },
    })
    await nextTick()
    await nextTick()
    expect(document.body.querySelector('[role="dialog"]')).not.toBeNull()

    store.handleMessage({ type: 'error', id: 9, code: 'no_such_card', message: 'Not there' })
    await nextTick()
    // Outside the table (so a dialog can't sit on it) and stacked above the dialogs' z-50.
    expect(banner()?.textContent).toContain('Not there')
    expect(wrapper.element.contains(banner())).toBe(false)
    // The region sits in the banners' column (`PlayTableBanners`), which carries the stacking.
    const column = document.body.querySelector('[data-play-banners]')
    expect(column?.className).toContain('z-[60]')
    expect(column?.contains(region())).toBe(true)
    expect(region()?.contains(banner())).toBe(true)

    vi.advanceTimersByTime(PLAY_ERROR_TTL_MS)
    await nextTick()
    expect(banner()).toBeNull()
  })

  it('keeps one live region mounted for the whole table, so each refusal is announced', async () => {
    // A `role="status"` node created already holding its text is often not read out; the
    // region has to be there, empty, before the text arrives.
    const { store } = mountTable()
    await nextTick()
    const live = region()
    expect(live?.getAttribute('role')).toBe('status')
    expect(live?.getAttribute('aria-live')).toBe('polite')
    expect(live?.textContent?.trim()).toBe('')

    store.handleMessage({ type: 'error', id: 1, code: 'invalid', message: 'No' })
    await nextTick()
    expect(region()).toBe(live)
    expect(live?.textContent).toContain('No')

    vi.advanceTimersByTime(PLAY_ERROR_TTL_MS)
    await nextTick()
    expect(region()).toBe(live)
    expect(live?.textContent?.trim()).toBe('')
  })

  it('shows the same refusal twice as two refusals', async () => {
    const { store } = mountTable()
    store.handleMessage({ type: 'error', id: 1, code: 'invalid', message: 'No' })
    await nextTick()
    const first = banner()
    store.handleMessage({ type: 'error', id: 2, code: 'invalid', message: 'No' })
    await nextTick()
    // A fresh element added to the live region, so it is announced again — not one message
    // that seems to linger.
    expect(banner()).not.toBeNull()
    expect(banner()).not.toBe(first)
  })

  it('reaches a phone whose log is a closed sheet, and never turns up there later', async () => {
    stubMatchMedia(PHONE)
    const { store, wrapper } = mountTable()
    store.handleMessage({ type: 'error', id: 1, code: 'seat_out', message: 'You are out' })
    await nextTick()
    expect(banner()?.textContent).toContain('You are out')

    vi.advanceTimersByTime(PLAY_ERROR_TTL_MS)
    await wrapper.get('button[aria-label="Open the log"]').trigger('click')
    await nextTick()
    await nextTick()
    expect(document.body.textContent).not.toContain('You are out')
  })
})

describe('PlayTable life and counters', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
  })

  afterEach(() => {
    while (mounted.length) mounted.pop()?.unmount()
    document.body.innerHTML = ''
  })

  function lifeBox(wrapper: ReturnType<typeof mount>) {
    return wrapper.get('input[aria-label="Set life total"]')
  }

  async function setLife(wrapper: ReturnType<typeof mount>, value: string) {
    await lifeBox(wrapper).setValue(value)
    lifeBox(wrapper)
      .element.closest('form')
      ?.dispatchEvent(new Event('submit', { bubbles: true }))
    await nextTick()
  }

  it("won't send a life jump the engine would refuse, and says why", async () => {
    const { wrapper, send } = mountTable()
    await setLife(wrapper, '2000')
    expect(send).not.toHaveBeenCalled()
    expect(wrapper.text()).toContain('Change life by at most 1000 at a time.')
    const set = wrapper.findAll('button').find((b) => b.text() === 'Set')
    expect(set?.attributes('disabled')).toBeDefined()
  })

  it('shows the real total right after a set, then the patched one, and keeps a typed draft', async () => {
    const { wrapper, store, send } = mountTable()
    await setLife(wrapper, '43')
    expect(send).toHaveBeenLastCalledWith({ type: 'life', delta: 3 })
    // Back to the total the table has, before any patch — so if the set is refused, there is
    // no phantom 43 in the box to begin with.
    expect((lifeBox(wrapper).element as HTMLInputElement).value).toBe('40')

    // Applied: the patch brings the new total into the box.
    store.handleMessage({
      type: 'patch',
      patch: patch(2, { seats: [{ ...store.seatById(MINE)!, life: 43 }] }),
    })
    await nextTick()
    expect((lifeBox(wrapper).element as HTMLInputElement).value).toBe('43')

    // A number still being typed is not clobbered by a refusal of something else.
    await lifeBox(wrapper).setValue('50')
    store.handleMessage({ type: 'error', id: 7, code: 'too_fast', message: 'Slow down' })
    await nextTick()
    expect((lifeBox(wrapper).element as HTMLInputElement).value).toBe('50')
  })

  it('disables a "−" on a total at zero, and enables it once there is something to take', async () => {
    const { wrapper, store, send } = mountTable()
    // A player counter at zero has no row at all (the rows are what the seat holds), so its
    // "−" can't be pressed; commander damage keeps a row per opponent, its "−" disabled.
    expect(wrapper.find('[aria-label="Less poison"]').exists()).toBe(false)
    const lessDamage = wrapper.get('[aria-label="Less commander damage from Bo"]')
    expect(lessDamage.attributes('disabled')).toBeDefined()
    await lessDamage.trigger('click')
    expect(send).not.toHaveBeenCalled()

    store.handleMessage({
      type: 'patch',
      patch: patch(2, {
        seats: [
          { ...store.seatById(MINE)!, counters: { poison: 1 }, commander_damage: { [THEIRS]: 2 } },
        ],
      }),
    })
    await nextTick()
    expect(wrapper.get('[aria-label="Less poison"]').attributes('disabled')).toBeUndefined()
    expect(
      wrapper.get('[aria-label="Less commander damage from Bo"]').attributes('disabled'),
    ).toBeUndefined()
    await wrapper.get('[aria-label="Less poison"]').trigger('click')
    expect(send).toHaveBeenLastCalledWith({ type: 'player_counter', name: 'poison', delta: -1 })
  })
})

describe('PlayTable dragging an attached card', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
  })

  afterEach(() => {
    while (mounted.length) mounted.pop()?.unmount()
    document.body.innerHTML = ''
  })

  /** My Elves wearing an equipment. */
  function equipped(): PlaySnapshot {
    const base = snapshot()
    return snapshot({
      seats: base.seats.map((s) => (s.id === MINE ? { ...s, battlefield: [111, 141] } : s)),
      cards: [
        ...base.cards,
        view(141, 'battlefield', MINE, def('Bonesplitter'), { attached_to: 111, x: 0.9, y: 0.9 }),
      ],
    })
  }

  /** My Pacifism on *their* Birds: attached, but drawn on my board at its own place. */
  function pacifyingTheirs(): PlaySnapshot {
    const base = snapshot()
    return snapshot({
      seats: base.seats.map((s) => (s.id === MINE ? { ...s, battlefield: [111, 141] } : s)),
      cards: [
        ...base.cards,
        view(141, 'battlefield', MINE, def('Pacifism'), { attached_to: 211, x: 0.8, y: 0.8 }),
      ],
    })
  }

  /**
   * Drag a card and drop it. `onto` is what the document reports under the pointer at the
   * drop (jsdom has no layout, so `elementFromPoint` is stubbed): nothing, or a board.
   */
  function drag(el: Element, onto: Element | null = null) {
    let asked = 0
    Object.defineProperty(document, 'elementFromPoint', {
      configurable: true,
      value: () => {
        asked += 1
        return onto
      },
    })
    try {
      pointer(el, 'pointerdown', 40, 40)
      pointer(window, 'pointermove', 140, 140)
      pointer(window, 'pointerup', 140, 140)
    } finally {
      delete (document as { elementFromPoint?: unknown }).elementFromPoint
    }
    // The drop really asked the document what was under it.
    expect(asked).toBeGreaterThan(0)
  }

  function myBoard(wrapper: ReturnType<typeof mount>): Element {
    return wrapper.get(`[data-play-drop="battlefield"][data-play-seat="${MINE}"]`).element
  }

  function positionsFor(send: ReturnType<typeof vi.fn>, card: number) {
    return send.mock.calls.filter(
      ([action]) => action.type === 'set_position' && action.card === card,
    )
  }

  it('sends no position for an attached card — it is drawn under its host regardless', () => {
    const { wrapper, send } = mountTable(equipped())
    drag(wrapper.get('[aria-label="Bonesplitter, attached"]').element)
    drag(wrapper.get('[aria-label="Bonesplitter, attached"]').element, myBoard(wrapper))
    expect(send).not.toHaveBeenCalledWith(expect.objectContaining({ type: 'set_position' }))
  })

  it("still drags a card attached to another seat's permanent — it is drawn at its own place", () => {
    // Their Birds is laid out on their board, not mine, so my Pacifism is drawn at its own
    // x/y: a drag has to move it, on the stream and on the drop, whatever the drop lands on.
    const { wrapper, send } = mountTable(pacifyingTheirs())
    drag(wrapper.get('[aria-label="Pacifism, attached"]').element)
    expect(positionsFor(send, 141)).toHaveLength(2)
    send.mockClear()
    drag(wrapper.get('[aria-label="Pacifism, attached"]').element, myBoard(wrapper))
    expect(positionsFor(send, 141).length).toBeGreaterThanOrEqual(1)
  })

  it('still moves the host, and its attachments with it', () => {
    const { wrapper, send } = mountTable(equipped())
    drag(wrapper.get('[aria-label="Llanowar Elves"]').element)
    expect(send).toHaveBeenCalledWith(expect.objectContaining({ type: 'set_position', card: 111 }))
  })
})

describe('PlayTable, the library without looking', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
  })

  afterEach(() => {
    while (mounted.length) mounted.pop()?.unmount()
    vi.restoreAllMocks()
    document.body.innerHTML = ''
  })

  /** A patch with this version, as the server sends one. */
  function patchAt(version: number, over: Partial<PlayPatch> = {}): PlayPatch {
    return {
      version,
      status: 'playing',
      seats: [],
      cards: [],
      removed: [],
      turn: { number: 3, active_seat: THEIRS, phase: 'main1' },
      table: { monarch: null, initiative: null, day_night: null },
      log: [],
      winner: null,
      ...over,
    }
  }

  /** A seat from the fixture snapshot, with its revealed library top replaced. */
  function seatWithTop(id: number, libraryTop: number[], keepsTop = false): PlaySeatSnapshot {
    const base = snapshot().seats.find((s) => s.id === id)!
    return { ...base, library_top: libraryTop, keeps_top_revealed: keepsTop }
  }

  /** Every library menu entry, plain or checkable. */
  const MENU_ITEMS = '[role="menuitem"], [role="menuitemcheckbox"]'

  /** Open my library pile's menu (the desktop rail) and pick an entry by its text. */
  async function pickLibrary(wrapper: ReturnType<typeof mount>, label: string) {
    const pile = wrapper.find('aside[aria-label="Your zones"] [data-play-drop="library"]')
    pile.element.dispatchEvent(new MouseEvent('click', { bubbles: true, button: 0 }))
    await nextTick()
    await nextTick()
    const item = [...document.body.querySelectorAll(MENU_ITEMS)].find(
      (el) => el.textContent?.trim() === label,
    )
    if (!(item instanceof HTMLElement)) throw new Error(`no library menu entry "${label}"`)
    item.dispatchEvent(new MouseEvent('click', { bubbles: true }))
    await nextTick()
    await nextTick()
  }

  /** Every entry the library menu currently lists. */
  async function libraryEntries(wrapper: ReturnType<typeof mount>): Promise<string[]> {
    const pile = wrapper.find('aside[aria-label="Your zones"] [data-play-drop="library"]')
    pile.element.dispatchEvent(new MouseEvent('click', { bubbles: true, button: 0 }))
    await nextTick()
    await nextTick()
    const entries = [...document.body.querySelectorAll(MENU_ITEMS)].map(
      (el) => el.textContent?.trim() ?? '',
    )
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))
    await nextTick()
    return entries
  }

  it('sends each no-look library move exactly as the engine reads it', async () => {
    const { wrapper, send } = mountTable()
    const prompt = vi.spyOn(window, 'prompt')

    prompt.mockReturnValueOnce('3')
    await pickLibrary(wrapper, 'Mill…')
    expect(send).toHaveBeenLastCalledWith({
      type: 'move_from_library',
      n: 3,
      zone: 'graveyard',
      from: 'top',
      face_down: false,
    })

    prompt.mockReturnValueOnce('2')
    await pickLibrary(wrapper, 'Exile from the top…')
    expect(send).toHaveBeenLastCalledWith({
      type: 'move_from_library',
      n: 2,
      zone: 'exile',
      from: 'top',
      face_down: false,
    })

    // The top card into exile face down, unseen: no count prompt, and nobody may look at it.
    prompt.mockClear()
    await pickLibrary(wrapper, 'Exile top card face down')
    expect(prompt).not.toHaveBeenCalled()
    expect(send).toHaveBeenLastCalledWith({
      type: 'move_from_library',
      n: 1,
      zone: 'exile',
      from: 'top',
      face_down: true,
    })

    await pickLibrary(wrapper, 'Play top card face down')
    expect(send).toHaveBeenLastCalledWith({
      type: 'move_from_library',
      n: 1,
      zone: 'battlefield',
      from: 'top',
      face_down: true,
    })

    await pickLibrary(wrapper, 'Bottom card to graveyard')
    expect(send).toHaveBeenLastCalledWith({
      type: 'move_from_library',
      n: 1,
      zone: 'graveyard',
      from: 'bottom',
      face_down: false,
    })

    await pickLibrary(wrapper, 'Draw from the bottom')
    expect(send).toHaveBeenLastCalledWith({
      type: 'move_from_library',
      n: 1,
      zone: 'hand',
      from: 'bottom',
      face_down: false,
    })

    prompt.mockReturnValueOnce('4')
    await pickLibrary(wrapper, 'Reveal the top…')
    expect(send).toHaveBeenLastCalledWith({ type: 'reveal_top', n: 4 })

    await pickLibrary(wrapper, 'Play with the top card revealed')
    expect(send).toHaveBeenLastCalledWith({ type: 'keep_top_revealed', on: true })

    prompt.mockReturnValueOnce('30')
    await pickLibrary(wrapper, 'Look at the top…')
    expect(send).toHaveBeenLastCalledWith({ type: 'look_top', n: 30 })
  })

  it('mills nothing for an out-of-range count, and says so on the table', async () => {
    const { wrapper, store, send } = mountTable()
    vi.spyOn(window, 'prompt').mockReturnValueOnce('0')
    await pickLibrary(wrapper, 'Mill…')
    expect(send).not.toHaveBeenCalled()
    // The same path a server refusal takes: the store's banner, teleported to the body.
    expect(store.lastError).toMatchObject({ id: null, code: 'invalid_count' })
    expect(store.lastError?.message).toBe('Enter a number from 1 to 30')
    await nextTick()
    expect(document.body.querySelector('[data-play-error]')?.textContent).toContain(
      'Enter a number from 1 to 30',
    )
  })

  // A mulligan shuffles the hand away in front of the table: a typo ("70" for "7") is refused
  // rather than clamped to a hand nobody asked for. 0..=30 is the engine's own bound.
  it('mulligans to the typed size, and refuses one out of range', async () => {
    const { wrapper, store, send } = mountTable()
    const prompt = vi.spyOn(window, 'prompt')
    for (const bad of ['70', '31', '-1', '6.5', 'seven']) {
      prompt.mockReturnValueOnce(bad)
      await pickLibrary(wrapper, 'Mulligan…')
      expect(send).not.toHaveBeenCalled()
      expect(store.lastError).toMatchObject({ id: null, code: 'invalid_count' })
      expect(store.lastError?.message).toBe('Enter a number from 0 to 30')
    }

    prompt.mockReturnValueOnce('6')
    await pickLibrary(wrapper, 'Mulligan…')
    expect(send).toHaveBeenLastCalledWith({ type: 'mulligan', hand_size: 6 })
    prompt.mockReturnValueOnce('0')
    await pickLibrary(wrapper, 'Mulligan…')
    expect(send).toHaveBeenLastCalledWith({ type: 'mulligan', hand_size: 0 })
  })

  it('offers "stop revealing" and the revealed view only while my top is showing', async () => {
    const { wrapper, store, send } = mountTable()
    expect(await libraryEntries(wrapper)).not.toContain('Stop revealing')

    store.handleMessage({
      type: 'patch',
      patch: patchAt(2, {
        seats: [seatWithTop(MINE, [141])],
        cards: [view(141, 'library', MINE, def('Ponder'), { revealed: true })],
      }),
    })
    await nextTick()
    const entries = await libraryEntries(wrapper)
    expect(entries).toContain('Stop revealing')
    expect(entries).toContain('View revealed cards')

    await pickLibrary(wrapper, 'Stop revealing')
    expect(send).toHaveBeenLastCalledWith({ type: 'reveal_top', n: 0 })
  })

  it('goes flat for a seat that conceded, all but viewing its revealed top', async () => {
    const { wrapper, store, send } = mountTable()
    const prompt = vi.spyOn(window, 'prompt')
    store.handleMessage({
      type: 'patch',
      patch: patchAt(2, {
        seats: [{ ...seatWithTop(MINE, [141]), out: true }],
        cards: [view(141, 'library', MINE, def('Ponder'), { revealed: true })],
      }),
    })
    await nextTick()
    const pile = wrapper.find('aside[aria-label="Your zones"] [data-play-drop="library"]')
    pile.element.dispatchEvent(new MouseEvent('click', { bubbles: true, button: 0 }))
    await nextTick()
    await nextTick()
    const items = [...document.body.querySelectorAll(MENU_ITEMS)]
    const enabled = items
      .filter((el) => !el.hasAttribute('data-disabled'))
      .map((el) => el.textContent?.trim())
    expect(enabled).toEqual(['View revealed cards'])
    for (const label of ['Mill…', 'Reveal the top…', 'Play with the top card revealed']) {
      expect(items.some((el) => el.textContent?.trim() === label)).toBe(true)
    }
    // Picking a flat entry asks nothing and sends nothing.
    const mill = items.find((el) => el.textContent?.trim() === 'Mill…') as HTMLElement
    mill.dispatchEvent(new MouseEvent('click', { bubbles: true }))
    await nextTick()
    expect(prompt).not.toHaveBeenCalled()
    expect(send).not.toHaveBeenCalled()
  })

  /** The standing-reveal entry's checked state, read off an opened menu. */
  async function standingRevealChecked(wrapper: ReturnType<typeof mount>): Promise<string | null> {
    const pile = wrapper.find('aside[aria-label="Your zones"] [data-play-drop="library"]')
    pile.element.dispatchEvent(new MouseEvent('click', { bubbles: true, button: 0 }))
    await nextTick()
    await nextTick()
    const item = [...document.body.querySelectorAll('[role="menuitemcheckbox"]')].find(
      (el) => el.textContent?.trim() === 'Play with the top card revealed',
    )
    const checked = item?.getAttribute('aria-checked') ?? null
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))
    await nextTick()
    return checked
  }

  it('does not offer "stop revealing" for the standing reveal alone', async () => {
    const { wrapper, store } = mountTable()
    store.handleMessage({
      type: 'patch',
      patch: patchAt(2, {
        seats: [seatWithTop(MINE, [141], true)],
        cards: [view(141, 'library', MINE, def('Ponder'), { revealed: true })],
      }),
    })
    await nextTick()
    const entries = await libraryEntries(wrapper)
    // The one card showing is the standing rule's: `reveal_top { n: 0 }` would be refused.
    expect(entries).not.toContain('Stop revealing')
    expect(entries).toContain('View revealed cards')
    // One entry for the standing reveal, never a second "stop playing with…" twin.
    expect(entries.filter((e) => e.includes('top card revealed'))).toEqual([
      'Play with the top card revealed',
    ])
  })

  it('offers "stop revealing" for a one-shot on top of the standing reveal', async () => {
    const { wrapper, store, send } = mountTable()
    store.handleMessage({
      type: 'patch',
      patch: patchAt(2, {
        seats: [seatWithTop(MINE, [141, 142], true)],
        cards: [
          view(141, 'library', MINE, def('Ponder'), { revealed: true }),
          view(142, 'library', MINE, def('Opt'), { revealed: true }),
        ],
      }),
    })
    await nextTick()
    expect(await libraryEntries(wrapper)).toContain('Stop revealing')
    await pickLibrary(wrapper, 'Stop revealing')
    expect(send).toHaveBeenLastCalledWith({ type: 'reveal_top', n: 0 })
  })

  it("checks the standing reveal from the server's flag, and asks for the opposite", async () => {
    const { wrapper, store, send } = mountTable()
    expect(await standingRevealChecked(wrapper)).toBe('false')
    await pickLibrary(wrapper, 'Play with the top card revealed')
    expect(send).toHaveBeenLastCalledWith({ type: 'keep_top_revealed', on: true })

    // The server turns it on (from this tab or any other): the check follows the patch.
    store.handleMessage({
      type: 'patch',
      patch: patchAt(2, {
        seats: [seatWithTop(MINE, [141], true)],
        cards: [view(141, 'library', MINE, def('Ponder'), { revealed: true })],
      }),
    })
    await nextTick()
    expect(await standingRevealChecked(wrapper)).toBe('true')
    await pickLibrary(wrapper, 'Play with the top card revealed')
    expect(send).toHaveBeenLastCalledWith({ type: 'keep_top_revealed', on: false })

    // And off again.
    store.handleMessage({
      type: 'patch',
      patch: patchAt(3, { seats: [seatWithTop(MINE, [])], removed: [141] }),
    })
    await nextTick()
    expect(await standingRevealChecked(wrapper)).toBe('false')
  })

  it('shows my revealed top on my own pile, and the card back again once it is hidden', async () => {
    const { wrapper, store } = mountTable()
    const pile = () =>
      wrapper.find('aside[aria-label="Your zones"] [data-play-drop="library"]').element
    expect(pile().querySelector('[data-play-card]')).toBeNull()

    store.handleMessage({
      type: 'patch',
      patch: patchAt(2, {
        seats: [seatWithTop(MINE, [141])],
        cards: [view(141, 'library', MINE, def('Ponder'), { revealed: true })],
      }),
    })
    await nextTick()
    expect(pile().getAttribute('aria-label')).toBe('Library, 92 cards, top card revealed: Ponder')
    expect(pile().querySelector('[data-play-card]')?.getAttribute('aria-label')).toBe('Ponder')
    expect(pile().querySelector('[data-play-revealed]')?.textContent?.trim()).toBe('1')

    // I draw it: the server drops it from everyone's view and my library top empties.
    store.handleMessage({
      type: 'patch',
      patch: patchAt(3, {
        seats: [{ ...seatWithTop(MINE, []), hand: [101, 102, 141], hand_count: 3 }],
        cards: [view(141, 'hand', MINE, def('Ponder'))],
      }),
    })
    await nextTick()
    expect(pile().querySelector('[data-play-card]')).toBeNull()
    expect(pile().querySelector('[data-play-revealed]')).toBeNull()
    expect(pile().getAttribute('aria-label')).toBe('Library, 92 cards')
  })

  it("shows an opponent's revealed top to me, opens it, and forgets it when it is hidden", async () => {
    const { wrapper, store } = mountTable()
    const board = () => wrapper.find('[aria-label="Bo, 37 life"]')
    expect(board().find('[data-play-revealed]').exists()).toBe(false)

    // Bo reveals the top two (a one-shot reveal): every viewer gets the cards.
    store.handleMessage({
      type: 'patch',
      patch: patchAt(2, {
        seats: [seatWithTop(THEIRS, [251, 252])],
        cards: [
          view(251, 'library', THEIRS, def('Brainstorm'), { revealed: true }),
          view(252, 'library', THEIRS, def('Counterspell'), { revealed: true }),
        ],
        log: [
          {
            id: 3,
            at: '2026-01-01T00:00:02Z',
            kind: 'action',
            seat: THEIRS,
            text: 'Bo revealed the top 2 cards of their library: Brainstorm, Counterspell',
          },
        ],
      }),
    })
    await nextTick()
    const chip = board().find('[data-play-revealed]')
    expect(chip.attributes('aria-label')).toBe(
      'Library 88, top 2 revealed: Brainstorm, Counterspell',
    )
    // The top card face up, in place of a count alone.
    expect(chip.find('[data-play-card]').attributes('aria-label')).toBe('Brainstorm')

    await chip.trigger('click')
    await nextTick()
    await nextTick()
    expect(document.body.textContent).toContain("Revealed on top of Bo's library")
    expect(
      document.body.querySelector('[role="dialog"] [aria-label="Counterspell"]'),
    ).not.toBeNull()

    // Bo shuffles: the reveal ends, both cards leave everyone's view.
    store.handleMessage({
      type: 'patch',
      patch: patchAt(3, { seats: [seatWithTop(THEIRS, [])], removed: [251, 252] }),
    })
    await nextTick()
    await nextTick()
    expect(board().find('[data-play-revealed]').exists()).toBe(false)
    expect(board().text()).toContain('Library 88')
    expect(store.card(251)).toBeUndefined()
    expect(document.body.querySelector('[aria-label="Counterspell"]')).toBeNull()
    // The viewer on them closed itself (reka keeps the node a moment to animate it out).
    expect(document.body.querySelector('[role="dialog"][data-state="open"]')).toBeNull()
  })
})
