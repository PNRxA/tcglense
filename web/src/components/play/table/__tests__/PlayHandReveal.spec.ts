import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { mount } from '@vue/test-utils'
import { nextTick } from 'vue'
import { createPinia, setActivePinia } from 'pinia'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import PlayTable from '../PlayTable.vue'
import PlayOpponentBoard from '../PlayOpponentBoard.vue'
import PlayOpponentStrip from '../PlayOpponentStrip.vue'
import PlayRevealedHand from '../PlayRevealedHand.vue'
import { usePlayRoomStore } from '@/stores/playRoom'
import type {
  PlayCardDef,
  PlayCardView,
  PlayPatch,
  PlaySeatSnapshot,
  PlaySnapshot,
  PlayZone,
} from '@/lib/api/play'

// Revealing and showing hand cards, end to end through the mounted table: what an opponent and
// a spectator see of a hand, what my own hand says about itself, and — the part a mocked
// single `send` never proved — that each control sends exactly the wire action it names after
// the menu is actually opened and the entry picked.

function def(name: string): PlayCardDef {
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
  }
}

function view(
  id: number,
  zone: PlayZone,
  seat: number,
  name: string,
  overrides: Partial<PlayCardView> = {},
): PlayCardView {
  return {
    id,
    def: def(name),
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
    flags: [],
    out: false,
    connected: true,
    library_count: 90,
    hand_count: 0,
    hand: [],
    battlefield: [],
    graveyard: [],
    exile: [],
    command: [],
    library_top: [],
    keeps_top_revealed: false,
    sideboard_count: 0,
    sideboard: [],
    ...overrides,
  }
}

const MINE = 1
const BO = 2
const CY = 3

/** Ana (me, two cards in hand), Bo and Cy across the table. */
function snapshot(
  opts: {
    myHand?: PlayCardView[]
    boHand?: PlayCardView[]
    /** Cards Bo shows on top of his library (`library_top`), top first. */
    boLibraryTop?: PlayCardView[]
    /** My seat has conceded. */
    meOut?: boolean
    viewer?: number | null
  } = {},
): PlaySnapshot {
  const myHand = opts.myHand ?? [
    view(101, 'hand', MINE, 'Sol Ring'),
    view(102, 'hand', MINE, 'Swords to Plowshares'),
  ]
  const boHand = opts.boHand ?? []
  const boTop = opts.boLibraryTop ?? []
  return {
    version: 1,
    status: 'playing',
    format: 'commander',
    starting_life: 40,
    viewer_seat: opts.viewer === undefined ? MINE : opts.viewer,
    seats: [
      seat({
        id: MINE,
        name: 'Ana',
        is_host: true,
        hand_count: myHand.length,
        hand: myHand.map((c) => c.id),
        out: opts.meOut ?? false,
      }),
      seat({
        id: BO,
        seat_index: 1,
        name: 'Bo',
        life: 37,
        hand_count: 5,
        hand: boHand.map((c) => c.id),
        library_top: boTop.map((c) => c.id),
      }),
      seat({ id: CY, seat_index: 2, name: 'Cy', is_assistant: true, hand_count: 6 }),
    ],
    cards: [...myHand, ...boHand, ...boTop],
    table: { monarch: null, initiative: null, day_night: null },
    turn: { number: 3, active_seat: BO, phase: 'main1' },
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
    turn: { number: 3, active_seat: BO, phase: 'main1' },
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

function mountTable(state: PlaySnapshot = snapshot()) {
  const store = usePlayRoomStore()
  store.game = 'mtg'
  store.code = 'ABC123'
  store.handleMessage({ type: 'snapshot', snapshot: state })
  const send = vi.spyOn(store, 'send').mockReturnValue(1)
  const wrapper = mount(PlayTable, {
    attachTo: document.body,
    global: { plugins: [[VueQueryPlugin, { queryClient: new QueryClient() }]] },
  })
  mounted.push(wrapper)
  return { wrapper, store, send }
}

async function settle() {
  for (let i = 0; i < 4; i += 1) await nextTick()
}

/** Open the hand menu the way a keyboard does, and list its entries (they portal to the body). */
async function openHandMenu(wrapper: ReturnType<typeof mount>): Promise<HTMLElement[]> {
  const trigger = wrapper.get('[data-play-hand-menu]')
  await trigger.trigger('keydown', { key: 'Enter' })
  await settle()
  return [...document.body.querySelectorAll<HTMLElement>('[data-play-hand-item]')]
}

function itemLabels(items: HTMLElement[]): string[] {
  return items.map((item) => item.textContent?.trim() ?? '')
}

async function pick(items: HTMLElement[], label: string) {
  const item = items.find((el) => el.textContent?.trim() === label)
  expect(item, `menu entry "${label}"`).toBeDefined()
  item!.click()
  await settle()
}

/** Open a card's context menu (right-click) and list its entries. */
async function openCardMenu(wrapper: ReturnType<typeof mount>, name: string) {
  const card = wrapper.get(`[aria-label="${name}"]`)
  card.element.dispatchEvent(
    new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 5, clientY: 5 }),
  )
  await settle()
  return [...document.body.querySelectorAll<HTMLElement>('[role="menuitem"]')]
}

describe('hand reveals: what other viewers see', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
  })

  afterEach(() => {
    while (mounted.length) mounted.pop()?.unmount()
    Reflect.deleteProperty(window, 'matchMedia')
    document.body.innerHTML = ''
  })

  it("labels an opponent's revealed and shown-only-to-me hand cards on their board", () => {
    const { wrapper } = mountTable(
      snapshot({
        boHand: [
          view(201, 'hand', BO, 'Counterspell', { revealed: true }),
          view(202, 'hand', BO, 'Brainstorm', { shown_to: [MINE] }),
        ],
      }),
    )
    const board = wrapper.get('[aria-label="Bo, 37 life"]')
    expect(board.findComponent(PlayRevealedHand).exists()).toBe(true)
    const revealed = board.get('[data-play-hand-visibility="revealed"]')
    expect(revealed.text()).toContain('Revealed from hand')
    expect(revealed.find('[aria-label="Counterspell"]').exists()).toBe(true)
    const shown = board.get('[data-play-hand-visibility="shown"]')
    expect(shown.text()).toContain('Shown only to you')
    expect(shown.find('[aria-label="Brainstorm"]').exists()).toBe(true)
    // Their hand is still a count; the cards are the visible subset of it.
    expect(board.text()).toContain('Hand 5')
  })

  it("keeps an opponent's revealed hand apart from their revealed library top", () => {
    // Both arrive as `revealed: true`; only the zone tells them apart, and each has its place.
    const { wrapper } = mountTable(
      snapshot({
        boHand: [view(201, 'hand', BO, 'Counterspell', { revealed: true })],
        boLibraryTop: [view(301, 'library', BO, 'Lightning Bolt', { revealed: true })],
      }),
    )
    const board = wrapper.get('[aria-label="Bo, 37 life"]')
    const hand = board.get('[data-play-revealed-hand]')
    expect(hand.find('[aria-label="Counterspell"]').exists()).toBe(true)
    expect(hand.find('[aria-label="Lightning Bolt"]').exists()).toBe(false)
    expect(hand.text()).toContain('Revealed from hand')
    const library = board.get('[data-play-revealed]')
    expect(library.text()).toContain('Library 90')
    expect(library.find('[aria-label="Lightning Bolt"]').exists()).toBe(true)
    expect(library.find('[aria-label="Counterspell"]').exists()).toBe(false)
  })

  it('draws nothing at all when no hand card is visible', () => {
    const { wrapper } = mountTable()
    const boards = wrapper.findAllComponents(PlayOpponentBoard)
    expect(boards).toHaveLength(2)
    expect(wrapper.find('[data-play-revealed-hand]').exists()).toBe(false)
    expect(wrapper.text()).not.toContain('Revealed from hand')
  })

  it("follows the patch stream: a revealed card appears, then goes when it's hidden", async () => {
    const { wrapper, store } = mountTable()
    const bo = () => wrapper.get('[aria-label="Bo, 37 life"]')
    store.handleMessage({
      type: 'patch',
      patch: patch(2, {
        seats: [{ ...store.seatById(BO)!, hand: [201] }],
        cards: [view(201, 'hand', BO, 'Counterspell', { revealed: true })],
      }),
    })
    await settle()
    expect(bo().find('[aria-label="Counterspell"]').exists()).toBe(true)

    store.handleMessage({
      type: 'patch',
      patch: patch(3, { seats: [{ ...store.seatById(BO)!, hand: [] }], removed: [201] }),
    })
    await settle()
    expect(bo().find('[aria-label="Counterspell"]').exists()).toBe(false)
    expect(bo().find('[data-play-revealed-hand]').exists()).toBe(false)
  })

  it('gives a spectator every seat, with the publicly revealed cards on it', () => {
    const { wrapper } = mountTable(
      snapshot({
        viewer: null,
        myHand: [view(101, 'hand', MINE, 'Sol Ring', { revealed: true })],
      }),
    )
    // A spectator has no hand row of their own…
    expect(wrapper.find('[data-play-drop="hand"]').exists()).toBe(false)
    // …and sees every seat as a board, Ana's revealed card on hers.
    expect(wrapper.findAllComponents(PlayOpponentBoard)).toHaveLength(3)
    const ana = wrapper.get('[aria-label="Ana, 40 life"]')
    expect(ana.get('[data-play-hand-visibility="revealed"]').text()).toContain('Revealed from hand')
    expect(ana.find('[aria-label="Sol Ring"]').exists()).toBe(true)
  })

  it('offers only a closer look at a card in their hand', async () => {
    const { wrapper } = mountTable(
      snapshot({ boHand: [view(201, 'hand', BO, 'Counterspell', { revealed: true })] }),
    )
    const items = await openCardMenu(wrapper, 'Counterspell')
    expect(itemLabels(items)).toEqual(['View larger'])
  })
})

describe('hand reveals on a phone', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
    stubMatchMedia((query) => query.includes('max-width') || query.includes('coarse'))
  })

  afterEach(() => {
    while (mounted.length) mounted.pop()?.unmount()
    Reflect.deleteProperty(window, 'matchMedia')
    document.body.innerHTML = ''
  })

  it("puts a visible-hand count on the opponent's chip, and the cards in their sheet", async () => {
    const { wrapper } = mountTable(
      snapshot({
        boHand: [
          view(201, 'hand', BO, 'Counterspell', { revealed: true }),
          view(202, 'hand', BO, 'Brainstorm', { shown_to: [MINE] }),
        ],
      }),
    )
    const strip = wrapper.getComponent(PlayOpponentStrip)
    const chip = strip.get('[aria-label="Bo, 37 life — open their board"]')
    expect(chip.get('[data-play-visible-hand]').text()).toBe('2')
    // A hand icon, never the eye the revealed-library-top chip uses — the two stay distinct.
    const visible = chip.get('[data-play-visible-hand]')
    expect(visible.attributes('aria-label')).toBe('2 of their hand cards visible to you')
    expect(visible.get('svg').classes().join(' ')).toMatch(/lucide-hand/)
    expect(visible.get('svg').classes().join(' ')).not.toMatch(/lucide-eye/)
    // Cy has shown nothing: no chip at all.
    expect(
      strip
        .get('[aria-label="Cy, 40 life — open their board"]')
        .find('[data-play-visible-hand]')
        .exists(),
    ).toBe(false)

    await chip.trigger('click')
    await settle()
    const sheet = document.body.querySelector('[data-play-revealed-hand]')
    expect(sheet?.textContent).toContain('Revealed from hand')
    expect(sheet?.textContent).toContain('Shown only to you')
  })

  it('keeps the hand menu reachable on a phone', async () => {
    const { wrapper, send } = mountTable()
    const items = await openHandMenu(wrapper)
    await pick(items, 'Reveal hand')
    expect(send).toHaveBeenCalledWith({ type: 'reveal_hand', revealed: true })
  })
})

describe('hand reveals: my own hand', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
  })

  afterEach(() => {
    while (mounted.length) mounted.pop()?.unmount()
    Reflect.deleteProperty(window, 'matchMedia')
    document.body.innerHTML = ''
  })

  it('reveals the whole hand in one action', async () => {
    const { wrapper, send } = mountTable()
    const items = await openHandMenu(wrapper)
    expect(itemLabels(items)).toEqual(['Reveal hand', 'Show hand to Bo', 'Show hand to Cy'])
    expect(document.body.textContent).toContain(
      'Shows the cards in your hand now — not cards you draw later.',
    )
    await pick(items, 'Reveal hand')
    expect(send).toHaveBeenCalledTimes(1)
    expect(send).toHaveBeenCalledWith({ type: 'reveal_hand', revealed: true })
  })

  it('offers "Hide hand" once a card is revealed, and sends it', async () => {
    const { wrapper, send } = mountTable(
      snapshot({
        myHand: [
          view(101, 'hand', MINE, 'Sol Ring', { revealed: true }),
          view(102, 'hand', MINE, 'Swords to Plowshares', { revealed: true }),
        ],
      }),
    )
    const items = await openHandMenu(wrapper)
    // Every card is revealed already: revealing again would be a refused no-op.
    expect(itemLabels(items)).not.toContain('Reveal hand')
    await pick(items, 'Hide hand')
    expect(send).toHaveBeenCalledWith({ type: 'reveal_hand', revealed: false })
  })

  it('shows the hand to the one seat picked (an assistant seat included)', async () => {
    const { wrapper, send } = mountTable()
    await pick(await openHandMenu(wrapper), 'Show hand to Cy')
    expect(send).toHaveBeenCalledTimes(1)
    expect(send).toHaveBeenCalledWith({ type: 'show_hand', seat: CY, cards: null, shown: true })
  })

  it('offers "Stop showing to" only for a seat that sees the hand, and sends it', async () => {
    const plain = mountTable()
    expect(itemLabels(await openHandMenu(plain.wrapper)).join()).not.toContain('Stop showing')
    while (mounted.length) mounted.pop()?.unmount()
    document.body.innerHTML = ''
    setActivePinia(createPinia())

    const { wrapper, send } = mountTable(
      snapshot({
        myHand: [
          view(101, 'hand', MINE, 'Sol Ring', { shown_to: [BO] }),
          view(102, 'hand', MINE, 'Swords to Plowshares'),
        ],
      }),
    )
    const items = await openHandMenu(wrapper)
    expect(itemLabels(items)).toContain('Stop showing to Bo')
    expect(itemLabels(items)).not.toContain('Stop showing to Cy')
    await pick(items, 'Stop showing to Bo')
    expect(send).toHaveBeenCalledWith({ type: 'show_hand', seat: BO, cards: null, shown: false })
  })

  it('marks a card I am showing privately with the names it is shown to', () => {
    const { wrapper } = mountTable(
      snapshot({
        myHand: [
          view(101, 'hand', MINE, 'Sol Ring', { shown_to: [BO, CY] }),
          view(102, 'hand', MINE, 'Swords to Plowshares', { revealed: true }),
        ],
      }),
    )
    const hand = wrapper.get('[data-play-drop="hand"]')
    const markers = hand.findAll('[data-play-shown-to]')
    expect(markers).toHaveLength(1)
    expect(markers[0]!.attributes('aria-label')).toBe('Shown to Bo, Cy')
    // On the left edge, under the "Revealed" chip: a fanned hand covers each card's right side.
    expect(markers[0]!.classes()).toEqual(expect.arrayContaining(['left-0.5', 'top-4']))
    expect(markers[0]!.classes()).not.toContain('right-0.5')
    // The publicly revealed one keeps the card's own "Revealed" chip.
    expect(hand.get('[aria-label="Swords to Plowshares"]').text()).toContain('Revealed')
  })

  it('offers one "Show to" per other seat in a card menu, each sending its own seat', async () => {
    // Both entries share the id `show_to`; their render key adds the seat (`menuActionKey`).
    const { wrapper, send } = mountTable()
    let items = await openCardMenu(wrapper, 'Sol Ring')
    expect(itemLabels(items).filter((label) => label.startsWith('Show to'))).toEqual([
      'Show to Bo',
      'Show to Cy',
    ])
    await pick(items, 'Show to Cy')
    expect(send).toHaveBeenCalledWith({ type: 'show_hand', seat: CY, cards: [101], shown: true })
    send.mockClear()
    items = await openCardMenu(wrapper, 'Sol Ring')
    await pick(items, 'Show to Bo')
    expect(send).toHaveBeenCalledWith({ type: 'show_hand', seat: BO, cards: [101], shown: true })
  })

  it('shows one card to one seat from its own menu, and stops showing it', async () => {
    const { wrapper, send } = mountTable(
      snapshot({
        myHand: [
          view(101, 'hand', MINE, 'Sol Ring', { shown_to: [CY] }),
          view(102, 'hand', MINE, 'Swords to Plowshares'),
        ],
      }),
    )
    let items = await openCardMenu(wrapper, 'Sol Ring')
    expect(itemLabels(items)).toEqual(
      expect.arrayContaining(['Show to Bo', 'Stop showing to Cy', 'Reveal']),
    )
    expect(itemLabels(items)).not.toContain('Show to Cy')
    await pick(items, 'Show to Bo')
    expect(send).toHaveBeenCalledWith({ type: 'show_hand', seat: BO, cards: [101], shown: true })

    send.mockClear()
    items = await openCardMenu(wrapper, 'Sol Ring')
    await pick(items, 'Stop showing to Cy')
    expect(send).toHaveBeenCalledWith({ type: 'show_hand', seat: CY, cards: [101], shown: false })
  })
})

describe('hand reveals: only a seat still in the game may reveal or show', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
  })

  afterEach(() => {
    while (mounted.length) mounted.pop()?.unmount()
    Reflect.deleteProperty(window, 'matchMedia')
    document.body.innerHTML = ''
  })

  it('disables the hand menu and leaves a card only "View larger" once my seat is out', async () => {
    const { wrapper, send } = mountTable(snapshot({ meOut: true }))
    expect(wrapper.get('[data-play-hand-menu]').attributes('disabled')).toBeDefined()
    const items = await openCardMenu(wrapper, 'Sol Ring')
    expect(itemLabels(items)).toEqual(['View larger'])
    expect(send).not.toHaveBeenCalled()
  })

  it('offers no reveal or show once the game has finished', async () => {
    const { wrapper } = mountTable({ ...snapshot(), status: 'finished', winner: BO })
    expect(wrapper.get('[data-play-hand-menu]').attributes('disabled')).toBeDefined()
    const labels = itemLabels(await openCardMenu(wrapper, 'Sol Ring'))
    expect(labels).not.toContain('Reveal')
    expect(labels.some((label) => label.startsWith('Show to'))).toBe(false)
  })
})
