import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import { defineComponent, h, nextTick } from 'vue'
import { mount } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import PlayLog from '../PlayLog.vue'
import { usePlayTable } from '@/composables/usePlayTable'
import { usePlayRoomStore } from '@/stores/playRoom'
import type { PlayLogEntry, PlaySnapshot } from '@/lib/api/play'

// The log follows its tail. The store keeps the newest 300 entries, so once a game is that
// long every new line also drops the oldest — the length stops changing, and following it
// would leave the newest line below the fold.

const MINE = 1
const LOG_CAP = 300

function entry(id: number): PlayLogEntry {
  return { id, at: '2026-01-01T00:00:00Z', kind: 'action', seat: null, text: `line ${id}` }
}

function snapshot(log: PlayLogEntry[]): PlaySnapshot {
  return {
    version: 1,
    status: 'playing',
    format: 'commander',
    starting_life: 40,
    viewer_seat: MINE,
    seats: [],
    cards: [],
    turn: { number: 1, active_seat: MINE, phase: 'main1' },
    log,
    table: { monarch: null, initiative: null, day_night: null },
    winner: null,
  }
}

const mounted: { unmount: () => void }[] = []

beforeEach(() => {
  setActivePinia(createPinia())
})

afterEach(() => {
  while (mounted.length) mounted.pop()?.unmount()
})

/** Record every `scrollTop` an `<ol>` is given, with a tall list (jsdom lays nothing out). */
function recordListScrolls(): { scrolls: number[]; restore: () => void } {
  const proto = HTMLOListElement.prototype
  const scrolls: number[] = []
  Object.defineProperty(proto, 'scrollHeight', { configurable: true, get: () => 5000 })
  Object.defineProperty(proto, 'scrollTop', {
    configurable: true,
    get: () => scrolls[scrolls.length - 1] ?? 0,
    set: (value: number) => {
      scrolls.push(value)
    },
  })
  return {
    scrolls,
    restore: () => {
      delete (proto as unknown as Record<string, unknown>).scrollHeight
      delete (proto as unknown as Record<string, unknown>).scrollTop
    },
  }
}

describe('PlayLog', () => {
  it('opens on its newest line — mounted in a sheet, or the panel re-expanded', async () => {
    const recorded = recordListScrolls()
    try {
      const store = usePlayRoomStore()
      store.handleMessage({
        type: 'snapshot',
        snapshot: snapshot(Array.from({ length: 40 }, (_, i) => entry(i + 1))),
      })
      let table: ReturnType<typeof usePlayTable> | null = null
      const Host = defineComponent({
        props: { inSheet: Boolean },
        setup(props) {
          table = usePlayTable()
          return () => h(PlayLog, { inSheet: props.inSheet })
        },
      })
      const options = {
        global: { plugins: [[VueQueryPlugin, { queryClient: new QueryClient() }]] as never },
      }
      // A sheet mounts the log the moment it opens.
      const sheet = mount(Host, { ...options, props: { inSheet: true } })
      mounted.push(sheet)
      await nextTick()
      expect(recorded.scrolls).toEqual([5000])
      sheet.unmount()
      mounted.pop()

      // The desktop panel: collapsed, then shown again — a fresh list, at the bottom.
      recorded.scrolls.length = 0
      const panel = mount(Host, options)
      mounted.push(panel)
      table!.logOpen.value = false
      await nextTick()
      recorded.scrolls.length = 0
      table!.logOpen.value = true
      await nextTick()
      await nextTick()
      expect(panel.find('ol').exists()).toBe(true)
      expect(recorded.scrolls).toEqual([5000])
    } finally {
      recorded.restore()
    }
  })

  it('keeps following the tail once the log is at its cap', async () => {
    const store = usePlayRoomStore()
    store.handleMessage({
      type: 'snapshot',
      snapshot: snapshot(Array.from({ length: LOG_CAP }, (_, i) => entry(i + 1))),
    })
    const Host = defineComponent({
      setup() {
        usePlayTable()
        return () => h(PlayLog, { inSheet: true })
      },
    })
    const wrapper = mount(Host, {
      global: { plugins: [[VueQueryPlugin, { queryClient: new QueryClient() }]] },
    })
    mounted.push(wrapper)
    const list = wrapper.get('ol').element
    let scrolledTo: number | null = null
    Object.defineProperty(list, 'scrollHeight', { configurable: true, get: () => 5000 })
    Object.defineProperty(list, 'scrollTop', {
      configurable: true,
      get: () => scrolledTo ?? 0,
      set: (value: number) => {
        scrolledTo = value
      },
    })

    store.handleMessage({
      type: 'patch',
      patch: {
        version: 2,
        status: 'playing',
        seats: [],
        cards: [],
        removed: [],
        turn: { number: 1, active_seat: MINE, phase: 'main1' },
        table: { monarch: null, initiative: null, day_night: null },
        log: [entry(LOG_CAP + 1)],
        winner: null,
      },
    })
    await nextTick()
    await nextTick()

    expect(store.log).toHaveLength(LOG_CAP)
    expect(wrapper.text()).toContain(`line ${LOG_CAP + 1}`)
    expect(scrolledTo).toBe(5000)
  })
})
