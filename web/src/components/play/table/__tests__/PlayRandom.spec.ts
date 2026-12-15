import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { defineComponent, h, nextTick } from 'vue'
import { mount } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import PlayAnnouncements from '../PlayAnnouncements.vue'
import PlayDiceMenu from '../PlayDiceMenu.vue'
import PlayHandMenu from '../PlayHandMenu.vue'
import PlayRollDialog from '../PlayRollDialog.vue'
import PlayTableBanners from '../PlayTableBanners.vue'
import PlayZoneRail from '../PlayZoneRail.vue'
import PlayZoneViewer from '../PlayZoneViewer.vue'
import { usePlayTable } from '@/composables/usePlayTable'
import { PLAY_ANNOUNCEMENT_MS } from '@/composables/usePlayAnnouncements'
import { usePlayRoomStore } from '@/stores/playRoom'
import type {
  PlayCardView,
  PlayLogEntry,
  PlayPatch,
  PlaySeatSnapshot,
  PlaySnapshot,
  PlayZone,
} from '@/lib/api/play'

// The at-random controls only ever *ask*: each test pins the exact action a control sends (the
// server draws the result), and the banner pins the one UX rule that matters — a live outcome
// is shown to everyone, a snapshot's backlog to no one.

const MINE = 1
const THEIRS = 2

function view(id: number, zone: PlayZone, seat: number, typeLine: string | null): PlayCardView {
  return {
    id,
    def:
      typeLine === null
        ? null
        : {
            card_id: `c${id}`,
            game: 'mtg',
            name: `Card ${id}`,
            faces: [
              {
                name: `Card ${id}`,
                mana_cost: null,
                type_line: typeLine,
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
          },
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
    visible_to: null,
    commander_casts: 0,
  }
}

function seat(over: Partial<PlaySeatSnapshot> & { id: number }): PlaySeatSnapshot {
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
    flags: [],
    ...over,
  }
}

function logEntry(id: number, kind: PlayLogEntry['kind'], text: string): PlayLogEntry {
  return { id, at: '2026-01-01T00:00:00Z', kind, seat: MINE, text }
}

function snapshot(over: Partial<PlaySnapshot> = {}): PlaySnapshot {
  return {
    version: 1,
    status: 'playing',
    format: 'commander',
    starting_life: 40,
    viewer_seat: MINE,
    seats: [
      seat({ id: MINE, name: 'Ana', hand_count: 2, hand: [101, 102], graveyard: [121, 122, 123] }),
      seat({ id: THEIRS, seat_index: 1, name: 'Bo', graveyard: [221], exile: [] }),
    ],
    cards: [
      view(101, 'hand', MINE, 'Instant'),
      view(102, 'hand', MINE, 'Creature'),
      view(121, 'graveyard', MINE, 'Artifact Creature — Golem'),
      view(122, 'graveyard', MINE, 'Sorcery'),
      view(123, 'graveyard', MINE, 'Legendary Creature — Elf'),
      view(221, 'graveyard', THEIRS, 'Creature — Bear'),
    ],
    turn: { number: 2, active_seat: MINE, phase: 'main1' },
    table: { monarch: null, initiative: null, day_night: null },
    log: [logEntry(7, 'random', 'Ana rolled a d20: 3')],
    winner: null,
    ...over,
  }
}

function patch(version: number, log: PlayLogEntry[]): PlayPatch {
  return {
    version,
    status: 'playing',
    seats: [],
    cards: [],
    removed: [],
    turn: { number: 2, active_seat: MINE, phase: 'main1' },
    table: { monarch: null, initiative: null, day_night: null },
    log,
    winner: null,
  }
}

const mounted: { unmount: () => void }[] = []

function mountTable(state: PlaySnapshot = snapshot()) {
  const store = usePlayRoomStore()
  store.game = 'mtg'
  store.handleMessage({ type: 'snapshot', snapshot: state })
  const send = vi.spyOn(store, 'send').mockReturnValue(1)
  let table: ReturnType<typeof usePlayTable> | undefined
  const Host = defineComponent({
    setup() {
      table = usePlayTable()
      return () =>
        h('div', [
          h(PlayDiceMenu),
          h(PlayHandMenu),
          h(PlayZoneRail),
          h('div', { class: 'relative' }, [h(PlayAnnouncements)]),
          h(PlayRollDialog),
          h(PlayZoneViewer),
        ])
    },
  })
  const wrapper = mount(Host, {
    attachTo: document.body,
    global: { plugins: [[VueQueryPlugin, { queryClient: new QueryClient() }]] },
  })
  mounted.push(wrapper)
  return { wrapper, store, send, table: table! }
}

const tick = () => new Promise((resolve) => setTimeout(resolve, 0))

function menuItem(label: string): HTMLElement | undefined {
  return [...document.body.querySelectorAll<HTMLElement>('[role="menuitem"]')].find((node) =>
    node.textContent?.trim().startsWith(label),
  )
}

/** Open a dropdown by its trigger, then pick the entry whose label starts with `label`. */
async function pick(trigger: HTMLElement | null | undefined, label: string) {
  if (!trigger) throw new Error('no trigger')
  trigger.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, button: 0 }))
  trigger.click()
  await tick()
  await nextTick()
  const item = menuItem(label)
  if (!item) throw new Error(`no menu item "${label}"`)
  item.click()
  await tick()
  await nextTick()
}

function byLabel(label: string): HTMLElement | null {
  return document.body.querySelector(`[aria-label="${label}"]`)
}

function button(label: string): HTMLButtonElement | undefined {
  return [...document.body.querySelectorAll('button')].find((b) => b.textContent?.trim() === label)
}

async function openMenu(trigger: HTMLElement | null | undefined) {
  trigger?.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, button: 0 }))
  trigger?.click()
  await tick()
  await nextTick()
}

/** The hand row's menu — reveal / show, and the at-random run. */
function handTrigger(): HTMLElement | null {
  return document.body.querySelector('[data-play-hand-menu]')
}

/** The library tile's menu (the rail is the laptop arrangement in jsdom). */
function libraryTrigger(): HTMLElement | null {
  return (
    document.body.querySelector('[aria-haspopup="menu"][data-play-drop="library"]') ??
    [...document.body.querySelectorAll<HTMLElement>('[aria-haspopup="menu"]')].find((el) =>
      el.textContent?.includes('Library'),
    ) ??
    null
  )
}

beforeEach(() => {
  setActivePinia(createPinia())
})

afterEach(() => {
  while (mounted.length) mounted.pop()?.unmount()
  document.body.innerHTML = ''
  vi.restoreAllMocks()
  vi.useRealTimers()
})

describe('the dice menu', () => {
  it('still rolls a d20 in one click, with nothing else in the action', async () => {
    const { send } = mountTable()
    await pick(byLabel('Roll or pick at random'), 'd20')
    expect(send).toHaveBeenCalledWith({ type: 'roll', sides: 20 })
  })

  it('rolls 3d6 from the custom dialog', async () => {
    const { send, table } = mountTable()
    await pick(byLabel('Roll or pick at random'), 'Custom roll')
    expect(table.rollOpen.value).toBe(true)
    const count = byLabel('Number of dice') as HTMLInputElement
    const sides = byLabel('Sides per die') as HTMLInputElement
    count.value = '3'
    count.dispatchEvent(new Event('input'))
    sides.value = '6'
    sides.dispatchEvent(new Event('input'))
    await nextTick()
    button('Roll 3d6')?.click()
    await nextTick()
    expect(send).toHaveBeenCalledWith({ type: 'roll', sides: 6, count: 3 })
    expect(table.rollOpen.value).toBe(false)
  })

  it('clamps an out-of-range custom roll, and omits count for one die', async () => {
    const { send, table } = mountTable()
    table.rollOpen.value = true
    await nextTick()
    await nextTick()
    const count = byLabel('Number of dice') as HTMLInputElement
    const sides = byLabel('Sides per die') as HTMLInputElement
    count.value = '50'
    count.dispatchEvent(new Event('input'))
    sides.value = '5000'
    sides.dispatchEvent(new Event('input'))
    await nextTick()
    button('Roll 20d1000')?.click()
    expect(send).toHaveBeenLastCalledWith({ type: 'roll', sides: 1000, count: 20 })

    await tick()
    table.rollOpen.value = true
    await tick()
    await nextTick()
    const sides2 = byLabel('Sides per die') as HTMLInputElement
    sides2.value = '1'
    sides2.dispatchEvent(new Event('input'))
    await nextTick()
    button('Roll d2')?.click()
    expect(send).toHaveBeenLastCalledWith({ type: 'roll', sides: 2 })
  })

  it('rolls a preset in one tap', async () => {
    const { send, table } = mountTable()
    table.rollOpen.value = true
    await nextTick()
    await nextTick()
    button('2d6')?.click()
    expect(send).toHaveBeenCalledWith({ type: 'roll', sides: 6, count: 2 })
  })

  it('picks a random player and a random opponent', async () => {
    const { send } = mountTable()
    await pick(byLabel('Roll or pick at random'), 'Random player')
    expect(send).toHaveBeenLastCalledWith({ type: 'random_player', opponent: false })
    await pick(byLabel('Roll or pick at random'), 'Random opponent')
    expect(send).toHaveBeenLastCalledWith({ type: 'random_player', opponent: true })
  })

  it('offers no random opponent when nobody else is still in the game', async () => {
    const base = snapshot()
    const { send, table } = mountTable(
      snapshot({ seats: base.seats.map((s) => (s.id === THEIRS ? { ...s, out: true } : s)) }),
    )
    expect(table.canPickOpponent.value).toBe(false)
    await openMenu(byLabel('Roll or pick at random'))
    expect(menuItem('Random opponent')?.hasAttribute('data-disabled')).toBe(true)
    table.randomPlayer(true)
    expect(send).not.toHaveBeenCalled()
  })
})

describe('random from hand', () => {
  it('sends the outcome and the typed count, from the hand menu', async () => {
    const { send } = mountTable()
    const prompt = vi.spyOn(window, 'prompt').mockReturnValue('2')
    await pick(handTrigger(), 'Discard at random')
    expect(prompt).toHaveBeenCalled()
    expect(send).toHaveBeenLastCalledWith({
      type: 'random_from_hand',
      count: 2,
      outcome: 'discard',
    })

    prompt.mockReturnValue('1')
    await pick(handTrigger(), 'Reveal at random')
    expect(send).toHaveBeenLastCalledWith({ type: 'random_from_hand', count: 1, outcome: 'reveal' })
  })

  // A random discard or exile is public and irreversible: "10" typed for "1" from a hand of
  // two must not throw the whole hand away, nor "0" one card — the library verbs' strict rule.
  it('sends nothing for a count the hand can’t meet, and says so on the table', async () => {
    const { store, send } = mountTable()
    const prompt = vi.spyOn(window, 'prompt')
    for (const bad of ['5', '0', '-1', '1.5', 'one']) {
      prompt.mockReturnValueOnce(bad)
      await pick(handTrigger(), 'Discard at random')
      expect(send).not.toHaveBeenCalled()
      expect(store.lastError).toMatchObject({ id: null, code: 'invalid_count' })
      expect(store.lastError?.message).toBe('Enter a number from 1 to 2')
    }
    // A cancel is no answer at all: nothing sent, nothing said.
    store.clearError()
    prompt.mockReturnValueOnce(null)
    await pick(handTrigger(), 'Exile at random')
    expect(send).not.toHaveBeenCalled()
    expect(store.lastError).toBeNull()
  })

  it('sits beside reveal / show in the hand menu, not in the library menu', async () => {
    mountTable()
    await openMenu(handTrigger())
    const labels = [...document.body.querySelectorAll<HTMLElement>('[role="menuitem"]')].map(
      (node) => node.textContent?.trim(),
    )
    expect(labels).toContain('Reveal hand')
    expect(labels).toEqual(
      expect.arrayContaining(['Discard at random…', 'Exile at random…', 'Reveal at random…']),
    )
    document.body.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))
    await tick()
    await openMenu(libraryTrigger())
    expect(menuItem('Discard at random')).toBeUndefined()
  })

  it('offers no reveal at random once every card in my hand is revealed', async () => {
    const base = snapshot()
    const { send } = mountTable(
      snapshot({
        cards: base.cards.map((c) => (c.zone === 'hand' ? { ...c, revealed: true } : c)),
      }),
    )
    await openMenu(handTrigger())
    expect(menuItem('Reveal at random')).toBeUndefined()
    expect(menuItem('Reveal hand')).toBeUndefined()
    expect(menuItem('Discard at random')).toBeDefined()
    expect(send).not.toHaveBeenCalled()
  })

  it('is unavailable with an empty hand', async () => {
    const base = snapshot()
    const { send, table } = mountTable(
      snapshot({
        seats: base.seats.map((s) => (s.id === MINE ? { ...s, hand: [], hand_count: 0 } : s)),
        cards: base.cards.filter((c) => c.zone !== 'hand'),
      }),
    )
    const prompt = vi.spyOn(window, 'prompt').mockReturnValue('1')
    expect(handTrigger()?.hasAttribute('disabled')).toBe(true)
    table.randomFromHand('exile')
    expect(prompt).not.toHaveBeenCalled()
    expect(send).not.toHaveBeenCalled()
  })
})

describe('picking a card at random from a pile', () => {
  async function openPile(table: ReturnType<typeof usePlayTable>, seatId: number) {
    table.openViewer({ kind: 'zone', seatId, zone: 'graveyard' })
    await nextTick()
    await nextTick()
    return [...document.body.querySelectorAll<HTMLButtonElement>('button')].find((b) =>
      b.textContent?.includes('Pick at random'),
    )
  }

  it('announces any card without proposing candidates, and keeps the viewer open', async () => {
    const { send, table } = mountTable()
    await pick(await openPile(table, MINE), 'Any card')
    expect(send).toHaveBeenCalledWith({ type: 'random_card', seat: MINE, zone: 'graveyard' })
    expect(table.viewer.value).not.toBeNull()
    expect(document.body.textContent).toContain('nothing moves')
  })

  it('proposes the ids of one card type', async () => {
    const { send, table } = mountTable()
    await pick(await openPile(table, MINE), 'Creature')
    expect(send).toHaveBeenCalledWith({
      type: 'random_card',
      seat: MINE,
      zone: 'graveyard',
      cards: [121, 123],
    })
  })

  it("works on an opponent's graveyard", async () => {
    const { send, table } = mountTable()
    await pick(await openPile(table, THEIRS), 'Any card')
    expect(send).toHaveBeenCalledWith({ type: 'random_card', seat: THEIRS, zone: 'graveyard' })
  })

  it('is disabled on an empty pile and for a spectator', async () => {
    const base = snapshot()
    const empty = mountTable(
      snapshot({ seats: base.seats.map((s) => (s.id === MINE ? { ...s, graveyard: [] } : s)) }),
    )
    expect((await openPile(empty.table, MINE))?.disabled).toBe(true)
    while (mounted.length) mounted.pop()?.unmount()
    document.body.innerHTML = ''
    setActivePinia(createPinia())

    const watcher = mountTable(snapshot({ viewer_seat: null }))
    expect((await openPile(watcher.table, MINE))?.disabled).toBe(true)
  })
})

describe('picking at random from an exile with face-down cards', () => {
  // Ana's exile: one face-up creature, and two face-down cards — one Ana may look at (her view
  // carries its definition) and one nobody may. Only the face-up one is the table's to pick.
  function exileState(cards: PlayCardView[]): PlaySnapshot {
    const base = snapshot()
    return snapshot({
      seats: base.seats.map((s) =>
        s.id === MINE ? { ...s, exile: cards.map((card) => card.id) } : s,
      ),
      cards: [...base.cards, ...cards],
    })
  }
  const faceUp = view(131, 'exile', MINE, 'Creature — Bear')
  const looked = { ...view(132, 'exile', MINE, 'Creature'), face_down: true, visible_to: MINE }
  const hidden = { ...view(133, 'exile', MINE, null), face_down: true }

  async function openExile(table: ReturnType<typeof usePlayTable>) {
    table.openViewer({ kind: 'zone', seatId: MINE, zone: 'exile' })
    await nextTick()
    await nextTick()
    return [...document.body.querySelectorAll<HTMLButtonElement>('button')].find((b) =>
      b.textContent?.includes('Pick at random'),
    )
  }

  it('counts and proposes only the face-up cards', async () => {
    const { send, table } = mountTable(exileState([faceUp, looked, hidden]))
    const trigger = await openExile(table)
    expect(trigger?.disabled).toBe(false)
    await openMenu(trigger)
    const creature = menuItem('Creature')
    expect(creature?.textContent).toContain('1')
    expect(creature?.textContent).not.toContain('2')
    creature?.click()
    await tick()
    await nextTick()
    expect(send).toHaveBeenCalledWith({
      type: 'random_card',
      seat: MINE,
      zone: 'exile',
      cards: [131],
    })
  })

  it('is disabled when every card there is face down, even one I may look at', async () => {
    const { table } = mountTable(exileState([looked, hidden]))
    expect((await openExile(table))?.disabled).toBe(true)
  })
})

describe('the sideboard viewer', () => {
  it('never offers a pick at random', async () => {
    const base = snapshot()
    const { table } = mountTable(
      snapshot({
        seats: base.seats.map((s) =>
          s.id === MINE ? { ...s, sideboard: [131], sideboard_count: 1 } : s,
        ),
        cards: [...base.cards, view(131, 'sideboard', MINE, 'Creature')],
      }),
    )
    table.openViewer({ kind: 'zone', seatId: MINE, zone: 'sideboard' })
    await nextTick()
    await nextTick()
    expect(document.body.textContent).toContain('Card 131')
    const pickButton = [...document.body.querySelectorAll('button')].find((b) =>
      b.textContent?.includes('Pick at random'),
    )
    expect(pickButton).toBeUndefined()
  })
})

describe('the banners together', () => {
  it('stacks a refusal and a live outcome in one column, the refusal first', async () => {
    const store = usePlayRoomStore()
    store.game = 'mtg'
    store.handleMessage({ type: 'snapshot', snapshot: snapshot() })
    const Host = defineComponent({
      setup() {
        usePlayTable()
        return () => h(PlayTableBanners)
      },
    })
    mounted.push(
      mount(Host, {
        attachTo: document.body,
        global: { plugins: [[VueQueryPlugin, { queryClient: new QueryClient() }]] },
      }),
    )
    store.handleMessage({
      type: 'patch',
      patch: patch(2, [logEntry(8, 'random', 'Ana rolled a d20: 17')]),
    })
    store.showError({ id: 3, code: 'not_your_card', message: "That card isn't yours" })
    await nextTick()

    const column = document.body.querySelector('[data-play-banners]')
    expect(column).not.toBeNull()
    // One fixed column, in flow: the two can grow but never overlap.
    expect(column?.className).toContain('fixed')
    expect(column?.className).toContain('flex-col')
    const regions = [...(column?.children ?? [])]
    expect(regions.map((r) => r.hasAttribute('data-play-error-region'))).toEqual([true, false])
    expect(regions[1]?.hasAttribute('data-play-announcements')).toBe(true)
    for (const region of regions) {
      expect(region.className).not.toMatch(/\b(absolute|fixed)\b/)
    }
    expect(column?.querySelector('[data-play-error]')?.textContent).toContain(
      "That card isn't yours",
    )
    expect(column?.querySelector('[data-play-announcements]')?.textContent).toContain(
      'Ana rolled a d20: 17',
    )
  })
})

describe('the announcement banner', () => {
  function shown(): string[] {
    const region = document.body.querySelector('[data-play-announcements]')
    return [...(region?.querySelectorAll('p') ?? [])].map((p) => p.textContent?.trim() ?? '')
  }

  it('is a polite live region that never replays the snapshot backlog', () => {
    mountTable()
    const region = document.body.querySelector('[data-play-announcements]')
    expect(region?.getAttribute('aria-live')).toBe('polite')
    expect(shown()).toEqual([])
  })

  it('shows a live outcome to a spectator, then dismisses it', async () => {
    vi.useFakeTimers()
    const { store } = mountTable(snapshot({ viewer_seat: null }))
    store.handleMessage({
      type: 'patch',
      patch: patch(2, [
        logEntry(8, 'action', 'Ana drew a card'),
        logEntry(9, 'random', 'Ana rolled 3d6: 4, 2, 6 (total 12)'),
      ]),
    })
    await nextTick()
    expect(shown()).toEqual(['Ana rolled 3d6: 4, 2, 6 (total 12)'])

    vi.advanceTimersByTime(PLAY_ANNOUNCEMENT_MS)
    await nextTick()
    expect(shown()).toEqual([])
  })

  it('shows the actor their own outcome, keeps the newest three, and stays quiet on resync', async () => {
    const { store } = mountTable()
    store.handleMessage({
      type: 'patch',
      patch: patch(2, [
        logEntry(8, 'random', 'Ana flipped a coin: heads'),
        logEntry(9, 'random', 'Ana picked a player at random: Bo'),
        logEntry(10, 'random', 'Ana rolled a d6: 4'),
        logEntry(11, 'random', 'Ana rolled a d8: 8'),
      ]),
    })
    await nextTick()
    expect(shown()).toEqual([
      'Ana picked a player at random: Bo',
      'Ana rolled a d6: 4',
      'Ana rolled a d8: 8',
    ])

    // A reconnect's snapshot carries a roll this client never saw live: it goes to the log only.
    store.dismissAnnouncement(9)
    store.dismissAnnouncement(10)
    store.dismissAnnouncement(11)
    store.handleMessage({
      type: 'snapshot',
      snapshot: snapshot({
        version: 5,
        log: [logEntry(12, 'random', 'Bo rolled a d20: 20')],
      }),
    })
    await nextTick()
    expect(shown()).toEqual([])
    expect(store.log.map((e) => e.id)).toEqual([12])

    // …and the next live line after it is news again.
    store.handleMessage({
      type: 'patch',
      patch: patch(6, [logEntry(13, 'random', 'Ana rolled a d4: 1')]),
    })
    await nextTick()
    expect(shown()).toEqual(['Ana rolled a d4: 1'])
  })
})
