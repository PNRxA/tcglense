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
    visible_to: null,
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

describe('PlayZoneViewer, a face-down card in exile', () => {
  // Seats: Ana (1, the default viewer), Bo (2), Cy (3). Every fixture is the card as *that*
  // viewer's socket carries it: the def only for the `visible_to` seat, the scrubbed id for
  // everyone else — so "is the name anywhere on screen" is a real leak test.
  const BO = 2
  const CY = 3

  function exiled(
    id: number,
    owner: number,
    visibleTo: number | null,
    viewer: number | null,
  ): PlayCardView {
    return {
      ...card(id, 'Lightning Bolt'),
      owner,
      controller: owner,
      zone: 'exile',
      face_down: true,
      visible_to: visibleTo,
      def: viewer !== null && viewer === visibleTo ? def('Lightning Bolt') : null,
    }
  }

  async function mountExile(opts: {
    viewer: number | null
    owner: number
    visibleTo: number | null
  }) {
    const store = usePlayRoomStore()
    const subject = exiled(9, opts.owner, opts.visibleTo, opts.viewer)
    const seats = [MINE, BO, CY].map((id, index) => ({
      ...seat(),
      id,
      seat_index: index,
      name: ['Ana', 'Bo', 'Cy'][index]!,
      hand: id === opts.viewer ? [] : null,
      exile: id === opts.owner ? [9] : [],
    }))
    store.handleMessage({
      type: 'snapshot',
      snapshot: { ...snapshot(), viewer_seat: opts.viewer, seats, cards: [subject] },
    })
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
    table!.openViewer({ kind: 'zone', seatId: opts.owner, zone: 'exile' })
    await nextTick()
    await nextTick()
    return { store, send, table: table! }
  }

  function cardEl(): HTMLElement | null {
    return document.body.querySelector('[data-play-card="9"]')
  }

  async function openMenu(): Promise<string[]> {
    const el = cardEl()
    el?.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, clientX: 5, clientY: 5 }))
    await nextTick()
    await nextTick()
    return [...document.body.querySelectorAll('[role="menuitem"]')].map(
      (item) => item.textContent?.trim() ?? '',
    )
  }

  it('shows the looker who owns it the face, marked face down, and says only they may look', async () => {
    await mountExile({ viewer: MINE, owner: MINE, visibleTo: MINE })
    expect(cardEl()?.getAttribute('aria-label')).toBe(
      'Lightning Bolt, face down, only you can see it',
    )
    expect(cardEl()?.textContent).toContain('Face down')
    expect(document.body.textContent).toContain('Only you may look')
    expect(buttons('Play')).toHaveLength(1)
    expect(buttons('Hand')).toHaveLength(1)
    expect(buttons('Face up')).toHaveLength(1)
  })

  it('shows the owner who may not look a back, but still its verbs', async () => {
    const { send } = await mountExile({ viewer: MINE, owner: MINE, visibleTo: BO })
    expect(cardEl()?.getAttribute('aria-label')).toBe('Face-down card, face down')
    expect(document.body.textContent).not.toContain('Lightning Bolt')
    expect(document.body.textContent).toContain('Only Bo may look')
    click(buttons('Face up')[0])
    expect(send).toHaveBeenLastCalledWith({ type: 'set_face_down', card: 9, face_down: false })
  })

  it("gives the looker of an opponent's card its verbs, sending it to the owner's hand", async () => {
    const { send } = await mountExile({ viewer: MINE, owner: BO, visibleTo: MINE })
    expect(cardEl()?.textContent).toContain('Face down')
    expect(document.body.textContent).toContain('Only you may look')
    expect(buttons('Hand')).toHaveLength(0)
    click(buttons("Owner's hand")[0])
    expect(send).toHaveBeenLastCalledWith({
      type: 'move_card',
      card: 9,
      zone: 'hand',
      placement: null,
      x: null,
      y: null,
      face_down: null,
    })
  })

  it('offers the owner-looker the whole menu: turn up, play, the looks, the moves', async () => {
    const { send } = await mountExile({ viewer: MINE, owner: MINE, visibleTo: MINE })
    const items = await openMenu()
    expect(items).toEqual([
      'Turn face up',
      'Play',
      'Play face down',
      'Let Bo look',
      'Let Cy look',
      'Let nobody look',
      'To hand',
      'To top of library',
      'To bottom of library',
      'To graveyard',
      'To command zone',
      'View larger',
    ])
    const letCy = [...document.body.querySelectorAll('[role="menuitem"]')].find(
      (item) => item.textContent?.trim() === 'Let Cy look',
    ) as HTMLElement
    letCy.click()
    await nextTick()
    expect(send).toHaveBeenLastCalledWith({ type: 'let_look', card: 9, seat: CY })
  })

  it('offers the owner who may not look the look back, and no view', async () => {
    await mountExile({ viewer: MINE, owner: MINE, visibleTo: BO })
    const items = await openMenu()
    expect(items).toContain('Look at it myself')
    expect(items).not.toContain('View larger')
    expect(items).not.toContain('Transform')
  })

  it("words a looker's menu as the owner's zones", async () => {
    await mountExile({ viewer: MINE, owner: BO, visibleTo: MINE })
    const items = await openMenu()
    expect(items).toEqual(
      expect.arrayContaining(["To owner's hand", "To owner's graveyard", 'Let Bo look']),
    )
    expect(items).not.toContain('Look at it myself')
  })

  it('shows a third seat a back with no verbs and no menu', async () => {
    await mountExile({ viewer: CY, owner: BO, visibleTo: MINE })
    expect(cardEl()?.getAttribute('aria-label')).toBe('Face-down card, face down')
    expect(document.body.textContent).not.toContain('Lightning Bolt')
    expect(document.body.textContent).toContain('Only Ana may look')
    expect(buttons('Play')).toHaveLength(0)
    expect(buttons('Face up')).toHaveLength(0)
    expect(await openMenu()).toEqual([])
  })

  it('shows a spectator a back with no verbs', async () => {
    await mountExile({ viewer: null, owner: BO, visibleTo: BO })
    expect(cardEl()?.getAttribute('aria-label')).toBe('Face-down card, face down')
    expect(document.body.textContent).not.toContain('Lightning Bolt')
    expect(document.body.textContent).toContain('Only Bo may look')
    expect(buttons('Play')).toHaveLength(0)
    expect(await openMenu()).toEqual([])
  })

  it('updates in place when the looker hands the look away', async () => {
    const { store } = await mountExile({ viewer: MINE, owner: MINE, visibleTo: MINE })
    expect(cardEl()?.textContent).toContain('Face down')
    store.handleMessage({
      type: 'patch',
      patch: {
        version: 2,
        status: 'playing',
        seats: [],
        cards: [exiled(9, MINE, BO, MINE)],
        removed: [],
        turn: { number: 1, active_seat: MINE, phase: 'main1' },
        log: [],
        winner: null,
      },
    })
    await nextTick()
    expect(cardEl()?.getAttribute('aria-label')).toBe('Face-down card, face down')
    expect(document.body.textContent).not.toContain('Lightning Bolt')
    expect(document.body.textContent).toContain('Only Bo may look')
  })

  it('offers turning a face-up exiled card of mine face down', async () => {
    const { store } = await mountExile({ viewer: MINE, owner: MINE, visibleTo: MINE })
    store.handleMessage({
      type: 'patch',
      patch: {
        version: 2,
        status: 'playing',
        seats: [],
        cards: [{ ...exiled(9, MINE, null, MINE), def: def('Opt'), face_down: false }],
        removed: [],
        turn: { number: 1, active_seat: MINE, phase: 'main1' },
        log: [],
        winner: null,
      },
    })
    await nextTick()
    expect(cardEl()?.textContent).not.toContain('Face down')
    const items = await openMenu()
    expect(items).toContain('Turn face down')
  })
})

describe('PlayZoneViewer, exiling face down out of a look', () => {
  it('sends the library move face down and drops the card from the photograph', async () => {
    const { send } = await mountViewer()
    expect(buttons('Exile face down')).toHaveLength(3)
    click(buttons('Exile face down')[1])
    await nextTick()
    expect(send).toHaveBeenLastCalledWith({
      type: 'move_library_card',
      card: 2,
      zone: 'exile',
      placement: 'top',
      x: null,
      y: null,
      face_down: true,
    })
    // The server re-mints it (2 comes back in `removed`); the look never names 2 again.
    expect(buttons('Exile face down')).toHaveLength(2)
    click(buttons('Put back in this order')[0])
    expect(send).toHaveBeenLastCalledWith({ type: 'reorder_top', cards: [1, 3] })
  })
})
