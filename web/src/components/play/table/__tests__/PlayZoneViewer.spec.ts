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
