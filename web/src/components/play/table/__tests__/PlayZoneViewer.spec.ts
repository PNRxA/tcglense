import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { defineComponent, h, nextTick } from 'vue'
import { mount } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import PlayZoneViewer from '../PlayZoneViewer.vue'
import { usePlayTable } from '@/composables/usePlayTable'
import { usePlayRoomStore } from '@/stores/playRoom'
import type {
  PlayCardDef,
  PlayCardView,
  PlayPatch,
  PlaySeatSnapshot,
  PlaySnapshot,
} from '@/lib/api/play'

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
    is_companion: false,
    is_sideboard: false,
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

function seat(overrides: Partial<PlaySeatSnapshot> = {}): PlaySeatSnapshot {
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
    library_top: [],
    keeps_top_revealed: false,
    hand_count: 0,
    hand: [],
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

/** The patch the server sends when my seat changes — here, only my library count matters. */
function libraryPatch(version: number, libraryCount: number): PlayPatch {
  return {
    version,
    status: 'playing',
    seats: [seat({ library_count: libraryCount })],
    cards: [],
    removed: [],
    turn: { number: 1, active_seat: MINE, phase: 'main1' },
    log: [],
    table: { monarch: null, initiative: null, day_night: null },
    winner: null,
  }
}

/** The action id the store stamped on the last frame sent. */
function lastId(send: ReturnType<typeof vi.spyOn>): number {
  const results = send.mock.results
  return results[results.length - 1]?.value as number
}

const mounted: Array<{ unmount: () => void }> = []

/** The viewer, inside a host that owns the table engine it injects. */
async function mountViewer() {
  const store = usePlayRoomStore()
  store.handleMessage({ type: 'snapshot', snapshot: snapshot() })
  // A fresh action id per send, as the real store stamps them — a refusal names one of them.
  let nextId = 0
  const send = vi.spyOn(store, 'send').mockImplementation(() => (nextId += 1))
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

/**
 * Open a dropdown from its trigger and pick an entry: reka opens on a primary-button `click`
 * and runs an item's `select` on its `click`.
 */
async function pickFromMenu(trigger: HTMLElement | null, label: string) {
  if (!trigger) throw new Error('no menu trigger')
  trigger.dispatchEvent(new MouseEvent('click', { bubbles: true, button: 0 }))
  await nextTick()
  await nextTick()
  const item = [...document.body.querySelectorAll('[role="menuitem"]')].find(
    (el) => el.textContent?.trim() === label,
  )
  if (!(item instanceof HTMLElement)) throw new Error(`no menu item "${label}"`)
  click(item)
  await nextTick()
  await nextTick()
}

function patch(version: number, over: Partial<PlayPatch> = {}): PlayPatch {
  return {
    version,
    status: 'playing',
    seats: [],
    cards: [],
    removed: [],
    turn: { number: 1, active_seat: MINE, phase: 'main1' },
    table: { monarch: null, initiative: null, day_night: null },
    log: [],
    winner: null,
    ...over,
  }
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
    expect(buttons('Shuffle & close')).toHaveLength(1)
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

describe('PlayZoneViewer, the per-card "more" moves on a look', () => {
  it('exiles one card of a look of three and keeps the other two usable', async () => {
    const { send } = await mountViewer()

    await pickFromMenu(byLabel('More for Brainstorm'), 'Exile')
    expect(send).toHaveBeenLastCalledWith({
      type: 'move_library_card',
      card: 2,
      zone: 'exile',
      placement: 'top',
      x: null,
      y: null,
      face_down: null,
    })
    // The exiled card leaves the look; the other two keep every button, with their own ids.
    expect(buttons('Hand')).toHaveLength(2)
    click(buttons('Bottom')[1])
    await nextTick()
    expect(send).toHaveBeenLastCalledWith(
      expect.objectContaining({ type: 'move_library_card', card: 3, placement: 'bottom' }),
    )
    click(buttons('Hand')[0])
    await nextTick()
    expect(send).toHaveBeenLastCalledWith(
      expect.objectContaining({ type: 'move_library_card', card: 1, zone: 'hand' }),
    )
    expect(buttons('Hand')).toHaveLength(0)
  })

  it('plays a card from the look face down, with no position', async () => {
    const { send } = await mountViewer()
    await pickFromMenu(byLabel('More for Ponder'), 'Play face down')
    expect(send).toHaveBeenLastCalledWith({
      type: 'move_library_card',
      card: 1,
      zone: 'battlefield',
      placement: null,
      x: null,
      y: null,
      face_down: true,
    })
  })

  /** The server's answer to one of my moves: a version bump and a log line, nothing shown. */
  function answered(version: number, text: string): PlayPatch {
    return patch(version, {
      seats: [seat()],
      log: [{ id: version, at: '2026-12-14T00:00:00Z', kind: 'action', seat: MINE, text }],
    })
  }

  it('reorders locally for an N-th inside the look, and puts back all three in that order', async () => {
    const { store, send } = await mountViewer()
    vi.spyOn(window, 'prompt').mockReturnValueOnce('2')
    await pickFromMenu(byLabel('More for Ponder'), 'N-th from the top…')

    // Second from the top of a look of three is still among the looked-at cards: nothing to
    // send (the move would leave it on top while the list dropped it, and the put-back would
    // then be refused for not naming every top card). It just takes its place in the list.
    expect(send).not.toHaveBeenCalled()
    expect(buttons('Hand')).toHaveLength(3)
    const names = [...document.body.querySelectorAll('[aria-label^="More for "]')].map((el) =>
      el.getAttribute('aria-label'),
    )
    expect(names).toEqual(['More for Brainstorm', 'More for Ponder', 'More for Preordain'])

    // Something unrelated happens on the table meanwhile: the look is untouched.
    store.handleMessage({ type: 'patch', patch: answered(2, 'Bo untaps.') })
    await nextTick()

    click(buttons('Put back in this order')[0])
    expect(send).toHaveBeenLastCalledWith({ type: 'reorder_top', cards: [2, 1, 3] })
    expect(send).toHaveBeenCalledTimes(1)
  })

  it('keeps an N-th at the last listed place local too, so bottom-random names all three', async () => {
    const { send } = await mountViewer()
    vi.spyOn(window, 'prompt').mockReturnValueOnce('3')
    await pickFromMenu(byLabel('More for Preordain'), 'N-th from the top…')
    // Third of three: the last listed place — a local move that changes nothing visible.
    expect(send).not.toHaveBeenCalled()
    click(buttons('Bottom in random order')[0])
    expect(send).toHaveBeenLastCalledWith({ type: 'bottom_random', cards: [1, 2, 3] })
  })

  it('sends an N-th deeper than the look, and puts back the two still on top', async () => {
    const { store, send } = await mountViewer()
    vi.spyOn(window, 'prompt').mockReturnValueOnce('7')
    await pickFromMenu(byLabel('More for Ponder'), 'N-th from the top…')
    expect(send).toHaveBeenLastCalledWith({
      type: 'move_library_card',
      card: 1,
      zone: 'library',
      placement: { from_top: 7 },
      x: null,
      y: null,
      face_down: null,
    })
    // It is below the looked-at cards now, so it leaves the list.
    expect(buttons('Hand')).toHaveLength(2)

    // The server accepts it: the library is the same size, the card is out of sight.
    store.handleMessage({
      type: 'patch',
      patch: answered(2, 'Ana puts a card from their library 7th from the top.'),
    })
    await nextTick()
    expect(buttons('Hand')).toHaveLength(2)

    click(buttons('Put back in this order')[0])
    expect(send).toHaveBeenLastCalledWith({ type: 'reorder_top', cards: [2, 3] })
  })

  it('after a card was pulled, an N-th inside what is left reorders against what is left', async () => {
    const { send } = await mountViewer()
    click(buttons('Hand')[0])
    await nextTick()
    // Two listed now (Brainstorm, Preordain), and they are the top two: "2" stays local,
    // "3" is past them and goes to the server.
    vi.spyOn(window, 'prompt').mockReturnValueOnce('2').mockReturnValueOnce('3')
    await pickFromMenu(byLabel('More for Brainstorm'), 'N-th from the top…')
    expect(send).toHaveBeenCalledTimes(1)
    await pickFromMenu(byLabel('More for Preordain'), 'N-th from the top…')
    expect(send).toHaveBeenLastCalledWith(
      expect.objectContaining({ card: 3, zone: 'library', placement: { from_top: 3 } }),
    )
    click(buttons('Put back in this order')[0])
    expect(send).toHaveBeenLastCalledWith({ type: 'reorder_top', cards: [2] })
  })

  it('sends an N-th from a library search straight away, whatever the number', async () => {
    const { store, send } = await mountViewer()
    store.handleMessage({ type: 'peek', peek: { kind: 'search_library', cards: PEEK } })
    await nextTick()
    await nextTick()
    vi.spyOn(window, 'prompt').mockReturnValueOnce('2')
    await pickFromMenu(byLabel('More for Ponder'), 'N-th from the top…')
    // No put-back here — the search ends in a shuffle, which any position survives.
    expect(send).toHaveBeenLastCalledWith(
      expect.objectContaining({ card: 1, zone: 'library', placement: { from_top: 2 } }),
    )
    expect(buttons('Hand')).toHaveLength(2)
    expect(buttons('Put back in this order')).toHaveLength(0)
  })

  it.each([['0'], ['top'], [null]])(
    'sends nothing and keeps the card listed for an N-th answer of %j',
    async (raw) => {
      const { send } = await mountViewer()
      vi.spyOn(window, 'prompt').mockReturnValueOnce(raw)
      await pickFromMenu(byLabel('More for Ponder'), 'N-th from the top…')
      expect(send).not.toHaveBeenCalled()
      expect(buttons('Hand')).toHaveLength(3)
    },
  )
})

describe('PlayZoneViewer, a revealed library top', () => {
  const BO = 2

  function bo(libraryTop: number[]): PlaySeatSnapshot {
    return {
      ...seat(),
      id: BO,
      seat_index: 1,
      name: 'Bo',
      is_host: false,
      hand: null,
      library_top: libraryTop,
    }
  }

  function theirs(id: number, name: string): PlayCardView {
    return { ...card(id, name), owner: BO, controller: BO, revealed: true }
  }

  it("shows an opponent's revealed top read-only, and closes when it stops showing", async () => {
    const { store, send, table } = await mountViewer()
    table.closeViewer()
    store.handleMessage({
      type: 'snapshot',
      snapshot: { ...snapshot(), seats: [seat(), bo([])] },
    })
    store.handleMessage({
      type: 'patch',
      patch: patch(2, {
        seats: [bo([901, 902])],
        cards: [theirs(901, 'Lotus Petal'), theirs(902, 'Opt')],
      }),
    })
    table.openRevealedTop(BO)
    await nextTick()
    await nextTick()

    expect(document.body.textContent).toContain("Revealed on top of Bo's library")
    expect(document.body.textContent).toContain('Lotus Petal')
    // Somebody else's library: nothing to press.
    expect(buttons('Hand')).toHaveLength(0)
    expect(buttons('Bottom')).toHaveLength(0)

    store.handleMessage({
      type: 'patch',
      patch: patch(3, { seats: [bo([])], removed: [901, 902] }),
    })
    await nextTick()
    await nextTick()
    expect(table.viewer.value).toBeNull()
    expect(document.body.textContent).not.toContain('Lotus Petal')
    expect(send).not.toHaveBeenCalled()
  })

  it('sends an N-th from my own revealed top straight away (it has no put-back)', async () => {
    const { store, send, table } = await mountViewer()
    table.closeViewer()
    const mine = (id: number, name: string): PlayCardView => ({ ...card(id, name), revealed: true })
    store.handleMessage({
      type: 'patch',
      patch: patch(2, {
        seats: [{ ...seat(), library_top: [801, 802] }],
        cards: [mine(801, 'Forest'), mine(802, 'Island')],
      }),
    })
    table.openRevealedTop(MINE)
    await nextTick()
    await nextTick()
    vi.spyOn(window, 'prompt').mockReturnValueOnce('2')
    await pickFromMenu(byLabel('More for Forest'), 'N-th from the top…')
    expect(send).toHaveBeenLastCalledWith(
      expect.objectContaining({ card: 801, zone: 'library', placement: { from_top: 2 } }),
    )
    expect(buttons('Put back in this order')).toHaveLength(0)
    expect(buttons('Bottom in random order')).toHaveLength(0)
  })

  it('moves my own revealed card without a peek, and the list follows the patches', async () => {
    const { store, send, table } = await mountViewer()
    table.closeViewer()
    const mine = (id: number, name: string): PlayCardView => ({ ...card(id, name), revealed: true })
    store.handleMessage({
      type: 'patch',
      patch: patch(2, {
        seats: [{ ...seat(), library_top: [801, 802] }],
        cards: [mine(801, 'Forest'), mine(802, 'Island')],
      }),
    })
    table.openRevealedTop(MINE)
    await nextTick()
    await nextTick()
    expect(buttons('Hand')).toHaveLength(2)

    // Courser of Kruphix: play the land off the top.
    click(buttons('Play')[0])
    await nextTick()
    expect(send).toHaveBeenLastCalledWith({
      type: 'move_library_card',
      card: 801,
      zone: 'battlefield',
      placement: null,
      x: null,
      y: null,
      face_down: null,
    })
    // The server moves it: it leaves the library top (and the map, as a library card).
    store.handleMessage({
      type: 'patch',
      patch: patch(3, {
        seats: [{ ...seat(), library_top: [802], battlefield: [801] }],
        cards: [{ ...mine(801, 'Forest'), zone: 'battlefield', revealed: false }],
      }),
    })
    await nextTick()
    await nextTick()
    expect(buttons('Hand')).toHaveLength(1)
    click(buttons('Bin')[0])
    await nextTick()
    expect(send).toHaveBeenLastCalledWith(
      expect.objectContaining({ type: 'move_library_card', card: 802, zone: 'graveyard' }),
    )
  })
})

describe('PlayZoneViewer, when the server forgets the peek', () => {
  // The engine clears a seat's peek on a shuffle, a draw, a mulligan or a card entering the
  // library; after that every move out of the dialog is refused `no_such_card`. The client
  // spec used to mock `send` and stop there, which is how a dialog that hid a card the server
  // never moved — and offered moves that could only fail — shipped. These play the whole
  // sequence: the press, the frame, and what the server answers.

  it('shuffles and closes from a search, rather than leaving a dead list open', async () => {
    const { store, send, table } = await mountViewer()
    store.handleMessage({ type: 'peek', peek: { kind: 'search_library', cards: PEEK } })
    await nextTick()

    click(buttons('Shuffle & close')[0])
    await nextTick()

    expect(send).toHaveBeenLastCalledWith({ type: 'shuffle' })
    // The shuffle cleared the server's peek, so nothing in the list is addressable any more.
    expect(table.viewer.value).toBeNull()
    expect(store.peek).toBeNull()
  })

  it('puts a refused pull back and says the library changed, with a way to look again', async () => {
    const { store, send } = await mountViewer()

    click(buttons('Hand')[1])
    await nextTick()
    expect(buttons('Hand')).toHaveLength(2)
    const pulledId = lastId(send)

    // The server had cleared the peek (another tab drew, say): the card never moved.
    store.handleMessage({
      type: 'error',
      id: pulledId,
      code: 'no_such_card',
      message: 'That card is not where you think it is',
    })
    await nextTick()

    // Back in the list, in its place — the dialog no longer claims it left the library...
    expect(buttons('Hand')).toHaveLength(3)
    expect(byLabel('Move Brainstorm up')).not.toBeNull()
    // ...and nothing that can only be refused is on offer any more.
    expect(document.body.querySelector('[data-play-peek-stale]')).not.toBeNull()
    expect(buttons('Hand').every((b) => (b as HTMLButtonElement).disabled)).toBe(true)
    expect(buttons('Put back in this order')[0]).toHaveProperty('disabled', true)
    expect(buttons('Bottom in random order')[0]).toHaveProperty('disabled', true)
    send.mockClear()
    click(buttons('Hand')[0])
    click(buttons('Put back in this order')[0])
    expect(send).not.toHaveBeenCalled()

    // Looking again is the player's press (it logs another "looked at"), for the same number.
    click(buttons('Look again')[0])
    expect(send).toHaveBeenLastCalledWith({ type: 'look_top', n: 3 })

    // The fresh answer is a fresh photograph: live again.
    store.handleMessage({ type: 'peek', peek: { kind: 'look_top', cards: PEEK.slice(1) } })
    await nextTick()
    expect(document.body.querySelector('[data-play-peek-stale]')).toBeNull()
    expect(buttons('Hand')).toHaveLength(2)
    expect(buttons('Hand').every((b) => !(b as HTMLButtonElement).disabled)).toBe(true)
  })

  it('goes stale on an id a shuffle re-minted, and offers no "more" move either', async () => {
    const { store, send } = await mountViewer()
    // A shuffle from another tab: the server re-mints every library id, so the old ones the
    // look shows arrive in `removed` (they were never in my map) and are simply unknown now.
    store.handleMessage({ type: 'patch', patch: { ...libraryPatch(2, 92), removed: [1, 2, 3] } })
    await nextTick()
    await pickFromMenu(byLabel('More for Ponder'), 'Exile')
    expect(send).toHaveBeenLastCalledWith(
      expect.objectContaining({ type: 'move_library_card', card: 1, zone: 'exile' }),
    )
    store.handleMessage({
      type: 'error',
      id: lastId(send),
      code: 'no_such_card',
      message: 'That card is not where you think it is',
    })
    await nextTick()
    expect(document.body.querySelector('[data-play-peek-stale]')).not.toBeNull()
    expect(buttons('Hand')).toHaveLength(3)
    expect(byLabel('More for Ponder')).toHaveProperty('disabled', true)
  })

  it('never calls my revealed top stale: a refused pull off it leaves the rest movable', async () => {
    const { store, send, table } = await mountViewer()
    table.closeViewer()
    await nextTick()
    const mine = (id: number, name: string): PlayCardView => ({ ...card(id, name), revealed: true })
    store.handleMessage({
      type: 'patch',
      patch: patch(2, {
        seats: [{ ...seat(), library_top: [801, 802] }],
        cards: [mine(801, 'Forest'), mine(802, 'Island')],
      }),
    })
    table.openRevealedTop(MINE)
    await nextTick()
    await nextTick()
    click(buttons('Hand')[0])
    store.handleMessage({
      type: 'error',
      id: lastId(send),
      code: 'no_such_card',
      message: 'That card is not where you think it is',
    })
    await nextTick()
    expect(document.body.querySelector('[data-play-peek-stale]')).toBeNull()
    expect(buttons('Hand').every((b) => !(b as HTMLButtonElement).disabled)).toBe(true)
    send.mockClear()
    click(buttons('Bin')[1])
    expect(send).toHaveBeenLastCalledWith(
      expect.objectContaining({ type: 'move_library_card', card: 802, zone: 'graveyard' }),
    )
  })

  it('searches again from a stale search', async () => {
    const { store, send } = await mountViewer()
    store.handleMessage({ type: 'peek', peek: { kind: 'search_library', cards: PEEK } })
    await nextTick()
    click(buttons('Hand')[0])
    await nextTick()
    store.handleMessage({ type: 'error', id: lastId(send), code: 'wrong_zone', message: 'Gone' })
    await nextTick()

    expect(buttons('Hand')).toHaveLength(3)
    click(buttons('Search again')[0])
    expect(send).toHaveBeenLastCalledWith({ type: 'search_library' })
  })

  it('puts back a pull refused for some other reason, without calling the peek stale', async () => {
    const { store, send } = await mountViewer()
    click(buttons('Bin')[0])
    await nextTick()
    store.handleMessage({ type: 'error', id: lastId(send), code: 'too_fast', message: 'Slow down' })
    await nextTick()

    // The card never moved, so it is listed — and the rest of the peek is still good.
    expect(buttons('Hand')).toHaveLength(3)
    expect(document.body.querySelector('[data-play-peek-stale]')).toBeNull()
    click(buttons('Put back in this order')[0])
    expect(send).toHaveBeenLastCalledWith({ type: 'reorder_top', cards: [1, 2, 3] })
  })

  it.each([
    ['first pull refused first', [0, 1]],
    ['second pull refused first', [1, 0]],
  ])('restores two refused pulls to the order the player had (%s)', async (_, order) => {
    // Pull Ponder, then Brainstorm; both refused for a reason that leaves the peek good. In
    // either order the list must read Ponder, Brainstorm, Preordain again — not the swap an
    // absolute index restores once the other pull has also left the list.
    const { store, send } = await mountViewer()
    click(buttons('Hand')[0])
    await nextTick()
    const ids = [lastId(send)]
    click(buttons('Hand')[0])
    await nextTick()
    ids.push(lastId(send))
    expect(buttons('Hand')).toHaveLength(1)

    for (const which of order) {
      store.handleMessage({ type: 'error', id: ids[which]!, code: 'too_fast', message: 'Slow' })
      await nextTick()
    }

    expect(buttons('Hand')).toHaveLength(3)
    click(buttons('Put back in this order')[0])
    expect(send).toHaveBeenLastCalledWith({ type: 'reorder_top', cards: [1, 2, 3] })
  })

  it('calls the peek stale when the connection drops with a pull unanswered', async () => {
    // The refusal would only ever come back on the socket that carried the pull, so once that
    // socket is gone the pull may have landed or been lost — nothing can say which.
    const { store, send } = await mountViewer()
    store.connection = 'open'
    click(buttons('Hand')[0])
    await nextTick()
    const pulledId = lastId(send)

    store.connection = 'reconnecting'
    await nextTick()
    expect(document.body.querySelector('[data-play-peek-stale]')).not.toBeNull()
    expect(buttons('Hand').every((b) => (b as HTMLButtonElement).disabled)).toBe(true)

    // A late echo of that id changes nothing: its bookkeeping went with the connection.
    store.connection = 'open'
    store.handleMessage({ type: 'error', id: pulledId, code: 'too_fast', message: 'Slow' })
    await nextTick()
    expect(buttons('Hand')).toHaveLength(2)
    click(buttons('Look again')[0])
    expect(send).toHaveBeenLastCalledWith({ type: 'look_top', n: 3 })
  })

  it('keeps a peek with nothing in flight live across a reconnect', async () => {
    const { store } = await mountViewer()
    store.connection = 'open'
    await nextTick()
    store.connection = 'reconnecting'
    await nextTick()
    store.connection = 'open'
    await nextTick()
    expect(document.body.querySelector('[data-play-peek-stale]')).toBeNull()
  })

  it("ignores a refusal of something that wasn't one of this peek's pulls", async () => {
    const { store } = await mountViewer()
    click(buttons('Hand')[0])
    await nextTick()
    store.handleMessage({ type: 'error', id: 999, code: 'no_such_card', message: 'Nope' })
    await nextTick()
    expect(buttons('Hand')).toHaveLength(2)
    expect(document.body.querySelector('[data-play-peek-stale]')).toBeNull()
  })

  it('takes my own pulls landing in stride', async () => {
    const { store } = await mountViewer()
    click(buttons('Hand')[0])
    await nextTick()
    click(buttons('Bottom')[0])
    await nextTick()
    // One card left the library (92 → 91); the bottoming stayed in it.
    store.handleMessage({ type: 'patch', patch: libraryPatch(2, 91) })
    store.handleMessage({ type: 'patch', patch: libraryPatch(3, 91) })
    await nextTick()
    expect(document.body.querySelector('[data-play-peek-stale]')).toBeNull()
    expect(buttons('Put back in this order')[0]).toHaveProperty('disabled', false)
  })

  it('notices a card entering the library behind the dialog', async () => {
    // A card put into my library clears my peek on the server. The count says so before the
    // next press would be refused.
    const { store } = await mountViewer()
    store.handleMessage({ type: 'patch', patch: libraryPatch(2, 93) })
    await nextTick()
    expect(document.body.querySelector('[data-play-peek-stale]')).not.toBeNull()
  })

  it('notices cards leaving the library that none of its pulls account for', async () => {
    // A draw from my other tab: the count falls by more than this dialog took.
    const { store } = await mountViewer()
    click(buttons('Hand')[0])
    await nextTick()
    store.handleMessage({ type: 'patch', patch: libraryPatch(2, 90) })
    await nextTick()
    expect(document.body.querySelector('[data-play-peek-stale]')).not.toBeNull()
  })

  it('offers no move out of a peek once my seat is out', async () => {
    const { store, send } = await mountViewer()
    store.handleMessage({
      type: 'patch',
      patch: { ...libraryPatch(2, 92), seats: [seat({ out: true })] },
    })
    await nextTick()
    expect(buttons('Hand').every((b) => (b as HTMLButtonElement).disabled)).toBe(true)
    click(buttons('Hand')[0])
    expect(send).not.toHaveBeenCalled()
  })
})
