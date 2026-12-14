import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { defineComponent, h, nextTick } from 'vue'
import { mount } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import PlayZoneViewer from '../PlayZoneViewer.vue'
import { usePlayTable } from '@/composables/usePlayTable'
import { usePlayRoomStore } from '@/stores/playRoom'
import type { PlayCardDef, PlayCardView, PlaySeatSnapshot, PlaySnapshot } from '@/lib/api/play'

// Looking at the top of your library is the one place on the table where the client holds a
// list the server does not: a peek is a photograph, and "put them back in this order" names
// every card in it. So the failure mode worth pinning is what happens when the photograph goes
// stale under the player's own hand — they pull one card out, then put the rest back.

const MINE = 1

function def(name: string): PlayCardDef {
  return {
    card_id: `id-${name.toLowerCase()}`,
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
    has_image: false,
    colors: [],
    cmc: 1,
    is_commander: false,
    is_token: false,
  }
}

function card(id: number, name: string): PlayCardView {
  return {
    id,
    def: def(name),
    owner: MINE,
    controller: MINE,
    zone: 'library',
    tapped: false,
    face_down: false,
    face_index: 0,
    revealed: false,
    counters: {},
    x: 0,
    y: 0,
    attached_to: null,
    power_toughness: null,
    commander_casts: 0,
  }
}

function seat(): PlaySeatSnapshot {
  return {
    id: MINE,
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
    library_count: 92,
    hand_count: 0,
    hand: [],
    battlefield: [],
    graveyard: [],
    exile: [],
    command: [],
  }
}

function snapshot(): PlaySnapshot {
  return {
    version: 1,
    status: 'playing',
    format: 'commander',
    starting_life: 40,
    viewer_seat: MINE,
    seats: [seat()],
    cards: [],
    turn: { number: 1, active_seat: MINE, phase: 'main1' },
    log: [],
    table: { monarch: null, initiative: null, day_night: null },
    winner: null,
  }
}

const PEEK = [card(1, 'Ponder'), card(2, 'Brainstorm'), card(3, 'Preordain')]

const mounted: Array<{ unmount: () => void }> = []

/** The viewer, inside a host that owns the table engine it injects. */
async function mountViewer() {
  const store = usePlayRoomStore()
  store.handleMessage({ type: 'snapshot', snapshot: snapshot() })
  const send = vi.spyOn(store, 'send').mockReturnValue(1)
  let table: ReturnType<typeof usePlayTable> | undefined
  const Host = defineComponent({
    setup() {
      table = usePlayTable()
      return () => h(PlayZoneViewer)
    },
  })
  mounted.push(
    mount(Host, { global: { plugins: [[VueQueryPlugin, { queryClient: new QueryClient() }]] } }),
  )
  // The viewer opens itself when a peek lands — the server answers `look_top` privately, so
  // nothing on the click path knows when it will arrive.
  store.handleMessage({ type: 'peek', peek: { kind: 'look_top', cards: PEEK } })
  await nextTick()
  await nextTick()
  return { store, send, table: table! }
}

/** The dialog portals to the body, so its buttons are found there rather than in the wrapper. */
function buttons(label: string): HTMLElement[] {
  return [...document.body.querySelectorAll('button')].filter(
    (button) => button.textContent?.trim() === label,
  )
}

/** An icon-only control, found by the name a screen reader would read. */
function byLabel(label: string): HTMLElement | null {
  return document.body.querySelector(`[aria-label="${label}"]`)
}

function click(el: HTMLElement | null | undefined) {
  el?.dispatchEvent(new Event('click', { bubbles: true }))
}

beforeEach(() => {
  setActivePinia(createPinia())
})

afterEach(() => {
  while (mounted.length) mounted.pop()?.unmount()
  document.body.innerHTML = ''
  vi.restoreAllMocks()
})

describe('PlayZoneViewer, looking at the top of the library', () => {
  it('puts back only the cards still on top after one is pulled out', async () => {
    const { send } = await mountViewer()
    expect(buttons('Hand')).toHaveLength(3)

    click(buttons('Hand')[1])
    await nextTick()

    expect(send).toHaveBeenCalledWith(
      expect.objectContaining({ type: 'move_library_card', card: 2, zone: 'hand' }),
    )
    // The card is in hand now, so it is gone from the dialog as well — a peek is a
    // photograph, and this one is out of date the moment anything moves.
    expect(buttons('Hand')).toHaveLength(2)

    click(buttons('Put back in this order')[0])

    // The engine refuses a `reorder_top` naming a card that is no longer in the library, so
    // sending the original three would throw away the ordering the player just did.
    expect(send).toHaveBeenCalledWith({ type: 'reorder_top', cards: [1, 3] })
  })

  it('plays a card it shows without a position, for the server to file into its row', async () => {
    const { send } = await mountViewer()
    click(buttons('Play')[0])
    await nextTick()
    expect(send).toHaveBeenCalledWith({
      type: 'move_library_card',
      card: 1,
      zone: 'battlefield',
      placement: null,
      x: null,
      y: null,
      face_down: null,
    })
  })

  it('keeps the order the player arranged, minus the card they took', async () => {
    const { send } = await mountViewer()

    // Order them Ponder → Preordain → Brainstorm, then take Ponder to hand: what goes back
    // has to be the arrangement they just made, minus the card that left.
    click(byLabel('Move Preordain up'))
    await nextTick()
    click(buttons('Hand')[0])
    await nextTick()
    click(buttons('Put back in this order')[0])

    expect(send).toHaveBeenLastCalledWith({ type: 'reorder_top', cards: [3, 2] })
  })

  it('drops a card taken out of a library search from the list too', async () => {
    const { store, send } = await mountViewer()
    store.handleMessage({ type: 'peek', peek: { kind: 'search_library', cards: PEEK } })
    await nextTick()
    expect(buttons('Hand')).toHaveLength(3)

    click(buttons('Hand')[0])
    await nextTick()

    // Same photograph, same staleness: a card already in hand sitting in the list invites a
    // second click that the engine can only refuse.
    expect(send).toHaveBeenCalledWith(
      expect.objectContaining({ type: 'move_library_card', zone: 'hand' }),
    )
    expect(buttons('Hand')).toHaveLength(2)
  })

  it('says nothing at all when every card was pulled out', async () => {
    const { send } = await mountViewer()

    for (let i = 0; i < 3; i += 1) {
      click(buttons('Hand')[0])
      await nextTick()
    }
    click(buttons('Put back in this order')[0])

    // An empty `reorder_top` is not an instruction, it's a rejection waiting to happen.
    expect(send).not.toHaveBeenCalledWith(expect.objectContaining({ type: 'reorder_top' }))
  })

  it('bottoms what is still listed in a random order and closes', async () => {
    const { store, send, table } = await mountViewer()

    // "Look at the top three, put one in your hand and the rest on the bottom in a random
    // order": the card taken is not in the list the server is asked to bury.
    click(buttons('Hand')[1])
    await nextTick()
    click(buttons('Bottom in random order')[0])
    await nextTick()

    // Only the ids — the order is the server's to draw, never the client's to choose.
    expect(send).toHaveBeenLastCalledWith({ type: 'bottom_random', cards: [1, 3] })
    expect(table.viewer.value).toBeNull()
    expect(store.peek).toBeNull()
  })

  it('puts back the rest in order after one card went to the bottom on its own', async () => {
    const { send } = await mountViewer()

    click(buttons('Bottom')[0])
    await nextTick()
    expect(send).toHaveBeenCalledWith(
      expect.objectContaining({
        type: 'move_library_card',
        card: 1,
        zone: 'library',
        placement: 'bottom',
      }),
    )
    click(buttons('Put back in this order')[0])

    expect(send).toHaveBeenLastCalledWith({ type: 'reorder_top', cards: [2, 3] })
  })

  it('bottoms the rest in a random order after one card went to the bottom on its own', async () => {
    const { send, table } = await mountViewer()

    click(buttons('Bottom')[0])
    await nextTick()
    click(buttons('Bottom in random order')[0])
    await nextTick()

    // The card already bottomed is out of the list: the server dropped it from the peek and
    // would refuse the whole action for naming it.
    expect(send).toHaveBeenLastCalledWith({ type: 'bottom_random', cards: [2, 3] })
    expect(table.viewer.value).toBeNull()
  })

  it('sends no empty bottom_random once every card was pulled out', async () => {
    const { send, table } = await mountViewer()

    for (let i = 0; i < 3; i += 1) {
      click(buttons('Hand')[0])
      await nextTick()
    }
    click(buttons('Bottom in random order')[0])
    await nextTick()

    expect(send).not.toHaveBeenCalledWith(expect.objectContaining({ type: 'bottom_random' }))
    expect(table.viewer.value).toBeNull()
  })

  it('disables the look-top footer while the table cannot act, and stays open', async () => {
    const { store, send, table } = await mountViewer()
    store.handleMessage({ type: 'snapshot', snapshot: { ...snapshot(), status: 'finished' } })
    await nextTick()

    const random = buttons('Bottom in random order')[0]
    const putBack = buttons('Put back in this order')[0]
    expect(random).toHaveProperty('disabled', true)
    expect(putBack).toHaveProperty('disabled', true)

    click(random)
    click(putBack)
    await nextTick()
    expect(send).not.toHaveBeenCalled()
    expect(table.viewer.value).not.toBeNull()
  })

  it('offers random bottoming only for a look at the top', async () => {
    const { store, table } = await mountViewer()
    expect(buttons('Bottom in random order')).toHaveLength(1)

    // A search shows the whole library: it ends in a shuffle, not a bottoming.
    store.handleMessage({ type: 'peek', peek: { kind: 'search_library', cards: PEEK } })
    await nextTick()
    expect(buttons('Shuffle')).toHaveLength(1)
    expect(buttons('Bottom in random order')).toHaveLength(0)

    // Nor does looking through a plain pile.
    table.closeViewer()
    await nextTick()
    table.openViewer({ kind: 'zone', seatId: MINE, zone: 'graveyard' })
    await nextTick()
    await nextTick()
    expect(buttons('Done')).toHaveLength(1)
    expect(buttons('Bottom in random order')).toHaveLength(0)
  })
})

describe('PlayZoneViewer, counters and commander tax off the battlefield', () => {
  const THEIRS = 2

  /** My exile (a suspended card) and command zone, plus their exile, then the viewer on `zone`. */
  async function mountPile(seatId: number, zone: 'exile' | 'command', { out = false } = {}) {
    const store = usePlayRoomStore()
    const suspended = { ...card(10, 'Lotus Bloom'), zone: 'exile' as const, counters: { time: 3 } }
    const commander = {
      ...card(11, 'Atraxa'),
      def: { ...def('Atraxa'), is_commander: true },
      zone: 'command' as const,
      commander_casts: 2,
    }
    const theirs = {
      ...card(20, 'Ancestral Vision'),
      owner: THEIRS,
      controller: THEIRS,
      zone: 'exile' as const,
      counters: { time: 4 },
    }
    store.handleMessage({
      type: 'snapshot',
      snapshot: {
        ...snapshot(),
        seats: [
          { ...seat(), exile: [10], command: [11], out },
          { ...seat(), id: THEIRS, seat_index: 1, name: 'Bo', exile: [20] },
        ],
        cards: [suspended, commander, theirs],
      },
    })
    const send = vi.spyOn(store, 'send').mockReturnValue(1)
    let table!: ReturnType<typeof usePlayTable>
    const Host = defineComponent({
      setup() {
        table = usePlayTable()
        return () => h(PlayZoneViewer)
      },
    })
    mounted.push(
      mount(Host, { global: { plugins: [[VueQueryPlugin, { queryClient: new QueryClient() }]] } }),
    )
    table.openViewer({ kind: 'zone', seatId, zone })
    await nextTick()
    await nextTick()
    return { store, send }
  }

  it('shows and steps the counters on my exiled card, exact payloads', async () => {
    const { store, send } = await mountPile(MINE, 'exile')
    expect(document.body.textContent).toContain('time 3')

    click(byLabel('Remove a time counter'))
    expect(send).toHaveBeenLastCalledWith({ type: 'counter', card: 10, name: 'time', delta: -1 })
    click(byLabel('Add a time counter'))
    expect(send).toHaveBeenLastCalledWith({ type: 'counter', card: 10, name: 'time', delta: 1 })

    // Ticked down to nothing by the server: the steppers go with the counter.
    store.handleMessage({
      type: 'patch',
      patch: {
        version: 2,
        status: 'playing',
        seats: [],
        cards: [{ ...store.card(10)!, counters: {} }],
        removed: [],
        turn: store.turn!,
        table: store.table,
        log: [],
        winner: null,
      },
    })
    await nextTick()
    expect(byLabel('Remove a time counter')).toBeNull()
  })

  it('shows my commander’s tax and records / undoes a cast', async () => {
    const { send } = await mountPile(MINE, 'command')
    expect(document.body.querySelector('[data-play-tax]')?.textContent?.trim()).toBe('Tax 4')
    expect(document.body.querySelector('[aria-label*="commander tax 4"]')).not.toBeNull()

    click(byLabel('Record a cast from the command zone'))
    expect(send).toHaveBeenLastCalledWith({ type: 'commander_cast', card: 11, delta: 1 })
    click(byLabel('Undo a cast from the command zone'))
    expect(send).toHaveBeenLastCalledWith({ type: 'commander_cast', card: 11, delta: -1 })
  })

  it('disables every stepper once my seat is out of the game', async () => {
    // The engine refuses every move from a seat that is out, so the buttons say so up front.
    const { send } = await mountPile(MINE, 'exile', { out: true })
    expect(document.body.textContent).toContain('time 3')
    for (const label of ['Remove a time counter', 'Add a time counter']) {
      expect(byLabel(label)).toHaveProperty('disabled', true)
      click(byLabel(label))
    }
    expect(send).not.toHaveBeenCalled()
  })

  it('disables the commander-cast steppers once my seat is out of the game', async () => {
    const { send } = await mountPile(MINE, 'command', { out: true })
    expect(document.body.querySelector('[data-play-tax]')?.textContent?.trim()).toBe('Tax 4')
    for (const label of [
      'Record a cast from the command zone',
      'Undo a cast from the command zone',
    ]) {
      expect(byLabel(label)).toHaveProperty('disabled', true)
      click(byLabel(label))
    }
    expect(send).not.toHaveBeenCalled()
  })

  it('shows their exiled card’s counters but offers me nothing to change', async () => {
    const { send } = await mountPile(THEIRS, 'exile')
    expect(
      document.body.querySelector('[aria-label*="Ancestral Vision"]')?.getAttribute('aria-label'),
    ).toContain('4 time counters')
    expect(document.body.textContent).toContain('time +4')
    expect(byLabel('Remove a time counter')).toBeNull()
    expect(send).not.toHaveBeenCalled()
  })
})
