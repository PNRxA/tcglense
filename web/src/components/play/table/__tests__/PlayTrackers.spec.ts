import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { defineComponent, h, nextTick, type Component } from 'vue'
import { mount } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'
import PlayLifePanel from '../PlayLifePanel.vue'
import PlaySeatMarkers from '../PlaySeatMarkers.vue'
import PlayTableIndicators from '../PlayTableIndicators.vue'
import PlayTrackerControls from '../PlayTrackerControls.vue'
import { usePlayTable } from '@/composables/usePlayTable'
import { usePlayRoomStore } from '@/stores/playRoom'
import { MAX_PLAYER_COUNTERS, normalizeCounterName } from '@/lib/playCounters'
import type { PlayAction, PlaySeatSnapshot, PlaySnapshot, PlayTableState } from '@/lib/api/play'

// Counters, trackers and designations, driven as flows rather than single clicks.
//
// The last bug in this area was a multi-step flow that broke while every single-action spec
// stayed green, because each spec mocked `send` and stopped there. So these specs put a tiny
// stand-in for the engine behind `send`: each action the UI sends is folded into the next
// patch exactly as the server would (a counter at zero disappears, a designation moves, a no-op
// is refused), and the next click reads the state that patch produced.

const MINE = 1
const THEIRS = 2
const NONE: PlayTableState = { monarch: null, initiative: null, day_night: null }

function seat(over: Partial<PlaySeatSnapshot> & { id: number }): PlaySeatSnapshot {
  return {
    seat_index: over.id - 1,
    name: over.id === MINE ? 'Ana' : 'Bo',
    is_host: over.id === MINE,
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
    hand_count: 0,
    hand: over.id === MINE ? [] : null,
    battlefield: [],
    graveyard: [],
    exile: [],
    command: [],
    sideboard_count: 0,
    sideboard: [],
    ...over,
  }
}

function snapshot(over: Partial<PlaySnapshot> = {}): PlaySnapshot {
  return {
    version: 1,
    status: 'playing',
    format: 'commander',
    starting_life: 40,
    viewer_seat: MINE,
    seats: [seat({ id: MINE }), seat({ id: THEIRS })],
    cards: [],
    turn: { number: 1, active_seat: MINE, phase: 'main1' },
    table: NONE,
    log: [],
    winner: null,
    ...over,
  }
}

const mounted: { unmount: () => void }[] = []

/**
 * Mount `component` under a host that owns the table engine, with `send` answered by a
 * miniature engine (see the file comment). `sent` records every action that went out.
 */
function mountWithEngine(component: Component, state: PlaySnapshot = snapshot()) {
  const store = usePlayRoomStore()
  store.handleMessage({ type: 'snapshot', snapshot: state })
  const sent: PlayAction[] = []
  vi.spyOn(store, 'send').mockImplementation((action: PlayAction) => {
    sent.push(action)
    serve(store, action)
    return sent.length
  })
  const Host = defineComponent({
    setup() {
      usePlayTable()
      return () => h(component)
    },
  })
  const wrapper = mount(Host)
  mounted.push(wrapper)
  return { store, sent, wrapper }
}

/** The slice of the engine these surfaces drive, answering with the patch it would send. */
function serve(store: ReturnType<typeof usePlayRoomStore>, action: PlayAction): void {
  const me = store.seatById(MINE)!
  let seats: PlaySeatSnapshot[] = []
  const table = { ...store.table }
  switch (action.type) {
    case 'player_counter': {
      const name = normalizeCounterName(action.name)!
      const before = me.counters[name] ?? 0
      const total = Math.max(0, before + action.delta)
      if (total === before) return // refused: "that counter is already at zero"
      if (before === 0 && Object.keys(me.counters).length >= MAX_PLAYER_COUNTERS) return
      const counters = { ...me.counters }
      if (total === 0) delete counters[name]
      else counters[name] = total
      seats = [{ ...me, counters }]
      break
    }
    case 'set_designation': {
      const holder = table[action.designation]
      if (action.held === (holder === MINE)) return
      table[action.designation] = action.held ? MINE : null
      break
    }
    case 'set_day_night':
      if (table.day_night === action.value) return
      table.day_night = action.value
      break
    case 'set_seat_flag': {
      if (me.flags.includes(action.flag) === action.on) return
      seats = [{ ...me, flags: action.on ? [action.flag] : [] }]
      break
    }
    default:
      return
  }
  store.handleMessage({
    type: 'patch',
    patch: {
      version: store.version + 1,
      status: 'playing',
      seats,
      cards: [],
      removed: [],
      turn: store.turn!,
      table,
      log: [],
      winner: null,
    },
  })
}

function byLabel(root: { find: (s: string) => { exists(): boolean } }, label: string) {
  return root.find(`[aria-label="${label}"]`)
}

beforeEach(() => {
  setActivePinia(createPinia())
})

afterEach(() => {
  while (mounted.length) mounted.pop()?.unmount()
  vi.restoreAllMocks()
})

describe('PlaySeatMarkers', () => {
  it('shows every non-zero counter, the flags and the designations, each labelled', () => {
    const wrapper = mount(PlaySeatMarkers, {
      props: {
        seat: seat({
          id: THEIRS,
          counters: { energy: 2, poison: 3, 'the ring': 1, experience: 0 },
          flags: ['citys_blessing'],
        }),
        table: { monarch: THEIRS, initiative: MINE, day_night: 'day' },
      },
    })
    const chips = wrapper.findAll('[role="listitem"]')
    expect(chips.map((chip) => chip.attributes('aria-label'))).toEqual([
      'Poison: 3',
      'Monarch',
      "City's blessing",
      'Energy: 2',
      'The ring: 1',
    ])
    // Poison keeps its emphasis; the rest of the counters are neutral.
    expect(chips[0]!.classes()).toContain('text-destructive')
    expect(chips[3]!.classes()).not.toContain('text-destructive')
    // A zero counter is not a counter, and the initiative is someone else's.
    expect(wrapper.text()).not.toContain('experience')
    expect(wrapper.text()).not.toContain('Initiative')
  })

  it('renders nothing for a seat with nothing to show', () => {
    const wrapper = mount(PlaySeatMarkers, { props: { seat: seat({ id: THEIRS }), table: NONE } })
    expect(wrapper.find('[data-play-seat-markers]').exists()).toBe(false)
  })

  it('folds past the limit into "+N" that names every hidden chip', () => {
    const counters = Object.fromEntries(
      Array.from({ length: 12 }, (_, i) => [`counter ${String(i).padStart(2, '0')}`, i + 1]),
    )
    const wrapper = mount(PlaySeatMarkers, {
      props: {
        seat: seat({ id: THEIRS, counters, flags: ['citys_blessing'] }),
        table: { monarch: THEIRS, initiative: THEIRS, day_night: null },
        limit: 3,
        dense: true,
      },
    })
    const chips = wrapper.findAll('[role="listitem"]')
    expect(chips).toHaveLength(3)
    const more = wrapper.find('[data-play-markers-more]')
    expect(more.text()).toBe('+13')
    expect(more.attributes('aria-label')).toContain('13 more: ')
    expect(more.attributes('aria-label')).toContain("City's blessing")
    expect(more.attributes('title')).toContain('Counter 11: 12')
    // Dense means one line that clips rather than wraps.
    expect(wrapper.find('[data-play-seat-markers]').classes()).toContain('flex-nowrap')
  })

  it('wraps every chip when there is no limit', () => {
    const counters = Object.fromEntries(Array.from({ length: 12 }, (_, i) => [`c${i}`, 1]))
    const wrapper = mount(PlaySeatMarkers, {
      props: { seat: seat({ id: THEIRS, counters }), table: NONE },
    })
    expect(wrapper.findAll('[role="listitem"]')).toHaveLength(12)
    expect(wrapper.find('[data-play-markers-more]').exists()).toBe(false)
    expect(wrapper.find('[data-play-seat-markers]').classes()).toContain('flex-wrap')
  })
})

describe('PlayLifePanel — player counters', () => {
  it('quick-adds a suggestion, steps it, and steps it down until it is gone', async () => {
    const { wrapper, sent, store } = mountWithEngine(PlayLifePanel)
    expect(byLabel(wrapper, 'Less energy').exists()).toBe(false)

    await wrapper.find('[data-play-suggest="energy"]').trigger('click')
    expect(sent).toEqual([{ type: 'player_counter', name: 'energy', delta: 1 }])
    await nextTick()
    // Now a row with −/+, and no longer a suggestion.
    expect(wrapper.find('[data-play-suggest="energy"]').exists()).toBe(false)
    expect(byLabel(wrapper, 'Less energy').exists()).toBe(true)

    await wrapper.find('[aria-label="More energy"]').trigger('click')
    expect(store.mySeat?.counters.energy).toBe(2)
    await wrapper.find('[aria-label="Less energy"]').trigger('click')
    await wrapper.find('[aria-label="Less energy"]').trigger('click')
    expect(sent.slice(1)).toEqual([
      { type: 'player_counter', name: 'energy', delta: 1 },
      { type: 'player_counter', name: 'energy', delta: -1 },
      { type: 'player_counter', name: 'energy', delta: -1 },
    ])
    await nextTick()
    // At zero the counter is gone, so there is no "−" left to send a refused no-op with.
    expect(store.mySeat?.counters).toEqual({})
    expect(byLabel(wrapper, 'Less energy').exists()).toBe(false)
    expect(wrapper.find('[data-play-suggest="energy"]').exists()).toBe(true)
  })

  it('adds a typed-in counter normalised the way the engine stores it', async () => {
    const { wrapper, sent, store } = mountWithEngine(PlayLifePanel)
    const input = wrapper.find('input[aria-label="Track another counter"]')
    expect(input.attributes('maxlength')).toBe('24')
    await input.setValue('  Lore   Counters ')
    // The second form in the panel (the first sets life).
    await wrapper.findAll('form')[1]!.trigger('submit')
    expect(sent[sent.length - 1]).toEqual({
      type: 'player_counter',
      name: 'lore counters',
      delta: 1,
    })
    expect(sent).toHaveLength(1)
    await nextTick()
    expect(store.mySeat?.counters).toEqual({ 'lore counters': 1 })
    expect(byLabel(wrapper, 'More lore counters').exists()).toBe(true)
    expect(
      (wrapper.find('input[aria-label="Track another counter"]').element as HTMLInputElement).value,
    ).toBe('')
  })

  it('disables every way to start a 13th counter, but existing ones still move', async () => {
    const counters = Object.fromEntries(
      Array.from({ length: MAX_PLAYER_COUNTERS }, (_, i) => [`c${i}`, 1]),
    )
    const { wrapper, sent } = mountWithEngine(
      PlayLifePanel,
      snapshot({ seats: [seat({ id: MINE, counters }), seat({ id: THEIRS })] }),
    )
    for (const suggestion of wrapper.findAll('[data-play-suggest]')) {
      expect(suggestion.attributes('disabled')).toBeDefined()
    }
    expect(
      wrapper.find('input[aria-label="Track another counter"]').attributes('disabled'),
    ).toBeDefined()
    expect(wrapper.text()).toContain('12 counters at most')
    await wrapper.find('[aria-label="More c3"]').trigger('click')
    expect(sent).toEqual([{ type: 'player_counter', name: 'c3', delta: 1 }])
  })

  it('disables "less commander damage" at zero', () => {
    const { wrapper } = mountWithEngine(
      PlayLifePanel,
      snapshot({
        seats: [seat({ id: MINE, commander_damage: { [THEIRS]: 0 } }), seat({ id: THEIRS })],
      }),
    )
    expect(
      wrapper.find('[aria-label="Less commander damage from Bo"]').attributes('disabled'),
    ).toBeDefined()
    expect(
      wrapper.find('[aria-label="More commander damage from Bo"]').attributes('disabled'),
    ).toBeUndefined()
  })
})

describe('PlayTrackerControls — monarch, initiative, blessing, day/night', () => {
  function designationButton(wrapper: ReturnType<typeof mount>, which: string) {
    return wrapper.find(`[data-play-designation="${which}"]`)
  }

  it('takes the monarch, then offers only giving it up; someone else taking it flips it back', async () => {
    const { wrapper, sent, store } = mountWithEngine(PlayTrackerControls)
    expect(designationButton(wrapper, 'monarch').text()).toBe('Take the monarch')

    await designationButton(wrapper, 'monarch').trigger('click')
    expect(sent).toEqual([{ type: 'set_designation', designation: 'monarch', held: true }])
    await nextTick()
    expect(store.table.monarch).toBe(MINE)
    expect(designationButton(wrapper, 'monarch').text()).toBe('Give up the monarch')

    // Bo takes it from me (their action, arriving as a patch).
    store.handleMessage({
      type: 'patch',
      patch: {
        version: store.version + 1,
        status: 'playing',
        seats: [],
        cards: [],
        removed: [],
        turn: store.turn!,
        table: { ...store.table, monarch: THEIRS },
        log: [],
        winner: null,
      },
    })
    await nextTick()
    expect(designationButton(wrapper, 'monarch').text()).toBe('Take the monarch')
    expect(wrapper.text()).toContain('Held by Bo')

    await designationButton(wrapper, 'monarch').trigger('click')
    await designationButton(wrapper, 'initiative').trigger('click')
    await nextTick()
    await designationButton(wrapper, 'initiative').trigger('click')
    expect(sent.slice(1)).toEqual([
      { type: 'set_designation', designation: 'monarch', held: true },
      { type: 'set_designation', designation: 'initiative', held: true },
      { type: 'set_designation', designation: 'initiative', held: false },
    ])
    await nextTick()
    expect(store.table).toEqual({ monarch: MINE, initiative: null, day_night: null })
  })

  it('makes it day, then night, then neither — the current choice disabled', async () => {
    const { wrapper, sent, store } = mountWithEngine(PlayTrackerControls)
    const choice = (value: string) => wrapper.find(`[data-play-day-night="${value}"]`)
    expect(choice('none').attributes('disabled')).toBeDefined()

    await choice('day').trigger('click')
    await nextTick()
    expect(choice('day').attributes('disabled')).toBeDefined()
    expect(choice('day').attributes('aria-pressed')).toBe('true')
    await choice('night').trigger('click')
    await nextTick()
    await choice('none').trigger('click')
    expect(sent).toEqual([
      { type: 'set_day_night', value: 'day' },
      { type: 'set_day_night', value: 'night' },
      { type: 'set_day_night', value: null },
    ])
    await nextTick()
    expect(store.table.day_night).toBeNull()
  })

  it('toggles my city’s blessing on and off', async () => {
    const { wrapper, sent } = mountWithEngine(PlayTrackerControls)
    const blessing = () => wrapper.find('[data-play-flag="citys_blessing"]')
    expect(blessing().attributes('aria-pressed')).toBe('false')
    await blessing().trigger('click')
    await nextTick()
    expect(blessing().attributes('aria-pressed')).toBe('true')
    await blessing().trigger('click')
    expect(sent).toEqual([
      { type: 'set_seat_flag', flag: 'citys_blessing', on: true },
      { type: 'set_seat_flag', flag: 'citys_blessing', on: false },
    ])
  })

  it('offers nothing to a seat that is out, a finished game, or a spectator', () => {
    const out = mountWithEngine(
      PlayTrackerControls,
      snapshot({ seats: [seat({ id: MINE, out: true }), seat({ id: THEIRS })] }),
    )
    for (const button of out.wrapper.findAll('button')) {
      expect(button.attributes('disabled')).toBeDefined()
    }
    out.wrapper.unmount()

    setActivePinia(createPinia())
    const finished = mountWithEngine(PlayTrackerControls, snapshot({ status: 'finished' }))
    for (const button of finished.wrapper.findAll('button')) {
      expect(button.attributes('disabled')).toBeDefined()
    }

    setActivePinia(createPinia())
    const spectator = mountWithEngine(PlayTrackerControls, snapshot({ viewer_seat: null }))
    expect(spectator.wrapper.find('[data-play-trackers]').exists()).toBe(false)
  })
})

describe('PlayTableIndicators', () => {
  it('shows day/night and who holds what, and nothing while none is set', async () => {
    const { wrapper, store } = mountWithEngine(PlayTableIndicators)
    expect(wrapper.find('[data-play-table-indicators]').exists()).toBe(false)

    store.handleMessage({
      type: 'patch',
      patch: {
        version: 2,
        status: 'playing',
        seats: [],
        cards: [],
        removed: [],
        turn: store.turn!,
        table: { monarch: THEIRS, initiative: MINE, day_night: 'night' },
        log: [],
        winner: null,
      },
    })
    await nextTick()
    expect(wrapper.find('[data-play-indicator="day_night"]').attributes('aria-label')).toBe(
      'It is night',
    )
    expect(wrapper.find('[data-play-indicator="monarch"]').attributes('aria-label')).toBe(
      'Monarch: Bo',
    )
    expect(wrapper.find('[data-play-indicator="initiative"]').attributes('aria-label')).toBe(
      'Initiative: you (Ana)',
    )
  })
})
