import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { mount } from '@vue/test-utils'
import { nextTick } from 'vue'
import { createPinia, setActivePinia } from 'pinia'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import PlayTable from '../PlayTable.vue'
import PlayCardMenu from '../PlayCardMenu.vue'
import PlayZoneVerbs from '../PlayZoneVerbs.vue'
import PlayHandMenu from '../PlayHandMenu.vue'
import { usePlayRoomStore } from '@/stores/playRoom'
import type { PlayCardView, PlaySeatSnapshot, PlaySnapshot, PlayZone } from '@/lib/api/play'

// Multi-select and the whole-zone verbs, through the mounted table — the markup, the menus and
// the confirm dialog — asserting the complete list of frames each flow sends.

const ME = 1
const THEM = 2

function view(
  id: number,
  zone: PlayZone,
  owner: number,
  overrides: Partial<PlayCardView> = {},
): PlayCardView {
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
          type_line: 'Creature',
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
    is_host: true,
    is_assistant: false,
    deck_name: null,
    life: 40,
    counters: {},
    commander_damage: {},
    out: false,
    flags: [],
    connected: true,
    library_count: 80,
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

function snapshot(): PlaySnapshot {
  return {
    version: 1,
    status: 'playing',
    format: 'commander',
    starting_life: 40,
    viewer_seat: ME,
    seats: [
      seat({
        id: ME,
        hand: [101, 102, 103],
        hand_count: 3,
        battlefield: [111, 112, 113],
        graveyard: [121, 122],
      }),
      seat({ id: THEM, seat_index: 1, name: 'Bo', is_host: false, battlefield: [211] }),
    ],
    cards: [
      view(101, 'hand', ME),
      view(102, 'hand', ME),
      view(103, 'hand', ME),
      view(111, 'battlefield', ME, { x: 0.2, y: 0.2 }),
      view(112, 'battlefield', ME, { x: 0.5, y: 0.2 }),
      view(113, 'battlefield', ME, { x: 0.8, y: 0.8 }),
      view(121, 'graveyard', ME),
      view(122, 'graveyard', ME),
      view(211, 'battlefield', THEM, { x: 0.2, y: 0.2 }),
    ],
    turn: { number: 2, active_seat: ME, phase: 'main1' },
    table: { monarch: null, initiative: null, day_night: null },
    log: [],
    winner: null,
  }
}

const mounted: { unmount: () => void }[] = []

/**
 * A whole-zone verb menu's script: the hand's run lives in the hand menu (`PlayHandMenu`), the
 * battlefield's and graveyard's in their own `PlayZoneVerbs`.
 */
function verbMenu(wrapper: ReturnType<typeof mount>, source: string) {
  type Menu = {
    verbs: { id: string; count: number }[]
    ask: (verb: { id: string; count: number }) => void
  }
  if (source === 'hand') {
    const vm = wrapper.findComponent(PlayHandMenu).vm as unknown as {
      wholeHand: Menu['verbs']
      askWhole: Menu['ask']
    }
    return { verbs: vm.wholeHand, ask: vm.askWhole }
  }
  return wrapper.findAllComponents(PlayZoneVerbs).find((c) => c.props('source') === source)!
    .vm as unknown as Menu
}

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

function pointer(target: EventTarget, type: string, x: number, y: number, extra = {}) {
  const event = new Event(type, { bubbles: true })
  Object.assign(event, { button: 0, clientX: x, clientY: y, pointerId: 1, ...extra })
  target.dispatchEvent(event)
}

/** A modifier click on a card button, the way a desktop player picks a card. */
function shiftClick(wrapper: ReturnType<typeof mount>, id: number) {
  const el = wrapper.find(`[data-play-card="${id}"]`).element
  pointer(el, 'pointerdown', 10, 10, { pointerType: 'mouse' })
  pointer(window, 'pointerup', 10, 10, { shiftKey: true })
}

/** The PlayCardMenu wrapping one card, with its script state readable. */
function menuOf(wrapper: ReturnType<typeof mount>, id: number) {
  const menu = wrapper
    .findAllComponents(PlayCardMenu)
    .find((m) => (m.props('card') as PlayCardView).id === id)!
  return menu.vm as unknown as {
    batch: boolean
    groups: { items: { key: string; run: () => void }[] }[]
  }
}

describe('PlayTable multi-select', () => {
  beforeEach(() => setActivePinia(createPinia()))
  afterEach(() => {
    while (mounted.length) mounted.pop()?.unmount()
    document.body.innerHTML = ''
  })

  it('rings the selected cards and says so to a screen reader', async () => {
    const { wrapper, send } = mountTable()
    shiftClick(wrapper, 111)
    shiftClick(wrapper, 113)
    await nextTick()
    const picked = wrapper.findAll('[data-play-picked]').map((el) => el.attributes('aria-label'))
    expect(picked).toEqual(['Card 111, selected', 'Card 113, selected'])
    expect(send).not.toHaveBeenCalled()
  })

  it('turns a selected card’s menu into the selection’s: one move_cards, then clear', async () => {
    const { wrapper, send } = mountTable()
    for (const id of [111, 112, 113]) shiftClick(wrapper, id)
    await nextTick()
    const menu = menuOf(wrapper, 112)
    expect(menu.batch).toBe(true)
    const entries = menu.groups.flatMap((g) => g.items)
    expect(entries.map((i) => i.key)).toContain('to_graveyard')
    // A card outside the selection keeps its own single-card menu.
    expect(menuOf(wrapper, 101).batch).toBe(false)

    entries.find((i) => i.key === 'to_graveyard')!.run()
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
    await nextTick()
    expect(wrapper.findAll('[data-play-picked]')).toHaveLength(0)
  })

  it('shows a selection bar whose buttons act on every selected card', async () => {
    const { wrapper, send } = mountTable()
    shiftClick(wrapper, 101)
    shiftClick(wrapper, 103)
    await nextTick()
    const bar = wrapper.find('[data-play-selection-bar]')
    expect(bar.text()).toContain('2 selected · Hand')
    await bar
      .findAll('button')
      .find((b) => b.text() === 'Graveyard')!
      .trigger('click')
    expect(send.mock.calls).toEqual([
      [
        {
          type: 'move_cards',
          cards: [101, 103],
          zone: 'graveyard',
          placement: 'top',
          face_down: null,
        },
      ],
    ])
    await nextTick()
    expect(wrapper.find('[data-play-selection-bar]').exists()).toBe(false)
  })

  it('selects what a drag rectangle covers on my board, and nothing of theirs', async () => {
    const { wrapper } = mountTable()
    const board = wrapper.find('[data-play-drop="battlefield"]').element as HTMLElement
    board.getBoundingClientRect = () =>
      ({ left: 0, top: 0, width: 1000, height: 500, right: 1000, bottom: 500 }) as DOMRect
    // From the top-left corner to just past the top row: 111 and 112, not 113 down at 0.8.
    pointer(board, 'pointerdown', 0, 0, { pointerType: 'mouse' })
    pointer(window, 'pointermove', 600, 150)
    await nextTick()
    expect(wrapper.find('[data-play-drop="battlefield"] .border-primary').exists()).toBe(true)
    pointer(window, 'pointerup', 600, 150)
    await nextTick()
    const picked = wrapper
      .findAll('[data-play-picked]')
      .map((el) => el.attributes('data-play-card'))
    expect(picked).toEqual(['111', '112'])

    // A click on empty board clears it.
    pointer(board, 'pointerdown', 900, 50, { pointerType: 'mouse' })
    pointer(window, 'pointerup', 900, 50)
    await nextTick()
    expect(wrapper.findAll('[data-play-picked]')).toHaveLength(0)
  })
})

describe('PlayTable whole-zone verbs', () => {
  beforeEach(() => setActivePinia(createPinia()))
  afterEach(() => {
    while (mounted.length) mounted.pop()?.unmount()
    document.body.innerHTML = ''
  })

  function verbs(wrapper: ReturnType<typeof mount>, source: string) {
    return verbMenu(wrapper, source)
  }

  async function confirmVerb(wrapper: ReturnType<typeof mount>, source: string, id: string) {
    const menu = verbs(wrapper, source)
    menu.ask(menu.verbs.find((v) => v.id === id)!)
    await nextTick()
    await nextTick()
    const confirm = document.body.querySelector('[data-play-confirm="zone-verb"]')
    expect(confirm).not.toBeNull()
    return confirm as HTMLElement
  }

  it('asks before discarding the hand and drawing seven, then sends both frames in order', async () => {
    const { wrapper, send } = mountTable()
    const confirm = await confirmVerb(wrapper, 'hand', 'hand_wheel')
    // Nothing goes out until the confirm is pressed.
    expect(send).not.toHaveBeenCalled()
    expect(document.body.textContent).toContain('the 3 cards in your hand')
    confirm.dispatchEvent(new Event('click', { bubbles: true }))
    expect(send.mock.calls).toEqual([
      [
        {
          type: 'move_cards',
          cards: [101, 102, 103],
          zone: 'graveyard',
          placement: 'top',
          face_down: null,
        },
      ],
      [{ type: 'draw', n: 7 }],
    ])
  })

  it('shuffles the graveyard in from its viewer: move_cards, then shuffle', async () => {
    const { wrapper, send } = mountTable()
    await wrapper.find('[data-play-drop="graveyard"]').trigger('click')
    await nextTick()
    const confirm = await confirmVerb(wrapper, 'graveyard', 'graveyard_shuffle_into_library')
    confirm.dispatchEvent(new Event('click', { bubbles: true }))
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

  it('redraws the hand with one redraw_hand', async () => {
    const { wrapper, send } = mountTable()
    const confirm = await confirmVerb(wrapper, 'hand', 'hand_redraw')
    confirm.dispatchEvent(new Event('click', { bubbles: true }))
    expect(send.mock.calls).toEqual([[{ type: 'redraw_hand', n: null }]])
  })

  it('wraths only my side of the table', async () => {
    const { wrapper, send } = mountTable()
    const confirm = await confirmVerb(wrapper, 'battlefield', 'permanents_to_graveyard')
    confirm.dispatchEvent(new Event('click', { bubbles: true }))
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
  })
})

describe('PlayTable multi-select regressions', () => {
  beforeEach(() => setActivePinia(createPinia()))
  afterEach(() => {
    while (mounted.length) mounted.pop()?.unmount()
    document.body.innerHTML = ''
  })

  function boardOf(wrapper: ReturnType<typeof mount>) {
    const board = wrapper.find('[data-play-drop="battlefield"]').element as HTMLElement
    board.getBoundingClientRect = () =>
      ({ left: 0, top: 0, width: 1000, height: 500, right: 1000, bottom: 500 }) as DOMRect
    return board
  }

  it('hit-tests a card at the board edge where it is drawn, not half off the board', async () => {
    const base = snapshot()
    const state: PlaySnapshot = {
      ...base,
      cards: base.cards.map((c) => (c.id === 111 ? { ...c, x: 0, y: 0.5 } : c)),
    }
    const { wrapper } = mountTable(state)
    const board = boardOf(wrapper)
    // 0.06–0.09 across: inside the drawn box (0–0.095), outside the raw centre's (±0.0475).
    pointer(board, 'pointerdown', 60, 200, { pointerType: 'mouse' })
    pointer(window, 'pointermove', 90, 300)
    pointer(window, 'pointerup', 90, 300)
    await nextTick()
    const picked = wrapper
      .findAll('[data-play-picked]')
      .map((el) => el.attributes('data-play-card'))
    expect(picked).toEqual(['111'])
  })

  it('shows the drag count only where the drop moves the whole selection', async () => {
    const { wrapper, send } = mountTable()
    shiftClick(wrapper, 111)
    shiftClick(wrapper, 113)
    await nextTick()
    const graveyard = wrapper.find('[data-play-drop="graveyard"]').element
    const board = boardOf(wrapper)
    let under: Element = board
    const original = document.elementFromPoint
    document.elementFromPoint = () => under
    const badge = () => document.body.querySelector('.fixed.z-50 span.bg-primary.rounded-full')
    try {
      pointer(wrapper.find('[data-play-card="113"]').element, 'pointerdown', 10, 10, {
        pointerType: 'mouse',
      })
      // Over my own board: a drop repositions just this card, so no count is promised.
      pointer(window, 'pointermove', 300, 300)
      await nextTick()
      expect(badge()).toBeNull()
      // Over the graveyard: the drop moves both.
      under = graveyard
      pointer(window, 'pointermove', 310, 310)
      await nextTick()
      expect(badge()?.textContent?.trim()).toBe('2')
      pointer(window, 'pointerup', 310, 310)
    } finally {
      document.elementFromPoint = original
    }
    expect(send).toHaveBeenLastCalledWith({
      type: 'move_cards',
      cards: [111, 113],
      zone: 'graveyard',
      placement: 'top',
      face_down: null,
    })
  })

  it('words a one-card zone verb in the singular', async () => {
    const base = snapshot()
    const state: PlaySnapshot = {
      ...base,
      seats: base.seats.map((s) => (s.id === ME ? { ...s, hand: [101], hand_count: 1 } : s)),
      cards: base.cards.filter((c) => c.id !== 102 && c.id !== 103),
    }
    const { wrapper } = mountTable(state)
    const menu = verbMenu(wrapper, 'hand')
    menu.ask(menu.verbs.find((v) => v.id === 'hand_to_graveyard')!)
    await nextTick()
    await nextTick()
    const text = document.body.querySelector('[data-play-dialog="zone-verb"]')?.textContent ?? ''
    expect(text).toContain('Put the 1 card in your hand into your graveyard.')
    expect(text).not.toContain('cards')
  })
})

describe('PlayTable multi-select and revealed hands', () => {
  beforeEach(() => setActivePinia(createPinia()))
  afterEach(() => {
    while (mounted.length) mounted.pop()?.unmount()
    document.body.innerHTML = ''
  })

  it("renders an opponent's revealed hand card but never lets it join a selection", async () => {
    const base = snapshot()
    const state: PlaySnapshot = {
      ...base,
      seats: base.seats.map((s) => (s.id === THEM ? { ...s, hand: [261], hand_count: 1 } : s)),
      cards: [...base.cards, view(261, 'hand', THEM, { revealed: true })],
    }
    const { wrapper, send } = mountTable(state)
    const theirs = wrapper.find('[data-play-card="261"]')
    expect(theirs.exists()).toBe(true)
    // Its menu offers no "Select…", and a modifier click picks nothing.
    const menu = wrapper
      .findAllComponents(PlayCardMenu)
      .find((m) => (m.props('card') as PlayCardView).id === 261)!
    expect((menu.vm as unknown as { offerSelect: boolean }).offerSelect).toBe(false)
    shiftClick(wrapper, 101)
    shiftClick(wrapper, 261)
    await nextTick()
    const picked = wrapper
      .findAll('[data-play-picked]')
      .map((el) => el.attributes('data-play-card'))
    expect(picked).toEqual(['101'])
    expect(send).not.toHaveBeenCalled()
  })
})

describe('the hand menu carries the whole-hand verbs', () => {
  beforeEach(() => setActivePinia(createPinia()))
  afterEach(() => {
    while (mounted.length) mounted.pop()?.unmount()
    document.body.innerHTML = ''
  })

  it('offers them as one run inside the hand menu, and no second hand menu exists', () => {
    const { wrapper } = mountTable()
    expect(wrapper.find('[data-play-zone-verbs="hand"]').exists()).toBe(false)
    expect(wrapper.findAll('[data-play-hand-menu]')).toHaveLength(1)
    expect(verbMenu(wrapper, 'hand').verbs.map((v) => v.id)).toEqual([
      'hand_to_graveyard',
      'hand_to_library_bottom',
      'hand_redraw',
      'hand_wheel',
    ])
  })
})

describe('a refused batch, through the table banners', () => {
  beforeEach(() => setActivePinia(createPinia()))
  afterEach(() => {
    while (mounted.length) mounted.pop()?.unmount()
    document.body.innerHTML = ''
  })

  it('shows the refusal in the banner column and puts the selection back', async () => {
    const { wrapper, store, send } = mountTable()
    send.mockReturnValue(5)
    shiftClick(wrapper, 111)
    shiftClick(wrapper, 113)
    await nextTick()
    const bar = wrapper.find('[data-play-selection-bar]')
    await bar
      .findAll('button')
      .find((b) => b.text() === 'Graveyard')!
      .trigger('click')
    await nextTick()
    expect(wrapper.findAll('[data-play-picked]')).toHaveLength(0)

    store.handleMessage({
      type: 'error',
      id: 5,
      code: 'not_your_card',
      message: 'that card is not yours',
    })
    await nextTick()
    const banners = document.body.querySelector('[data-play-banners]')
    expect(banners?.querySelector('[data-play-error]')?.textContent).toContain(
      'that card is not yours',
    )
    const picked = wrapper
      .findAll('[data-play-picked]')
      .map((el) => el.attributes('data-play-card'))
    expect(picked).toEqual(['111', '113'])
  })
})
