import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { defineComponent, h, ref, type Ref } from 'vue'
import { mount } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { COMMIT_DELAY_MS } from '@/composables/useLifeTaps'
import { LIVE_REFRESH_MS } from '@/lib/lifeLiveRefresh'
import { useShellStore } from '@/stores/shell'

// The live game's write guard: every write on the open game (a tap commit, a correction, an
// undo, a finish) cancels a background read already in flight *before* it is sent and keeps the
// live refetch off until it settles — so a read answered before the write can never land after
// its response. The session read and the mutations are stubbed; the tap engine is the real one.

/** A promise the test resolves by hand, to hold a write "in flight". */
function deferred<T = unknown>() {
  let resolve!: (value: T) => void
  const promise = new Promise<T>((r) => (resolve = r))
  return { promise, resolve }
}

const stubs = vi.hoisted(() => ({
  log: [] as string[],
  interval: undefined as Ref<number | false> | undefined,
  data: undefined as Ref<{ session: { status: string } }> | undefined,
  adjust: vi.fn<(vars: unknown) => Promise<unknown>>(),
  undo: vi.fn<(vars: unknown) => Promise<unknown>>(),
  finish: vi.fn<(vars: unknown) => Promise<unknown>>(),
}))

vi.mock('@/composables/useLifeCounter', async () => {
  const { ref } = await import('vue')
  const mutation = (fn: (vars: unknown) => Promise<unknown>) => () => ({
    mutateAsync: fn,
    isPending: ref(false),
  })
  return {
    useLifeSessionQuery: (
      _game: unknown,
      _session: unknown,
      _enabled: unknown,
      interval: Ref<number | false>,
    ) => {
      stubs.interval = interval
      const data = ref({
        session: {
          id: 7,
          status: 'active',
          layout: '',
          counters: [],
          started_at: '2026-12-01T00:00:00Z',
          finished_at: null,
          players: [{ id: 1, life: 40, rotation: 0 }],
        },
        events: [],
        counters: [],
      })
      stubs.data = data
      return { data, isError: ref(false), error: ref(null) }
    },
    useAdjustLifeMutation: mutation((vars) => stubs.adjust(vars)),
    useUndoLifeEventMutation: mutation((vars) => stubs.undo(vars)),
    useFinishLifeSessionMutation: mutation((vars) => stubs.finish(vars)),
  }
})
vi.mock('@/composables/usePublicConfig', async () => {
  const { computed } = await import('vue')
  return { useLifeDevicesEnabled: () => computed(() => true) }
})
vi.mock('@/composables/useWakeLock', () => ({ useWakeLock: () => ({}) }))

const { useLifeSession } = await import('@/composables/useLifeSession')

const KEY = ['life-session', 'mtg', 7]

function setup() {
  const qc = new QueryClient()
  vi.spyOn(qc, 'cancelQueries').mockImplementation(async (filters) => {
    stubs.log.push(`cancel ${JSON.stringify(filters?.queryKey)}`)
  })
  let engine!: ReturnType<typeof useLifeSession>
  mount(
    defineComponent({
      setup() {
        engine = useLifeSession(ref('mtg'), ref(7))
        return () => h('div')
      },
    }),
    { global: { plugins: [[VueQueryPlugin, { queryClient: qc }]] } },
  )
  return engine
}

/** Let the engine's chained promises and watchers run. */
async function settle() {
  for (let i = 0; i < 10; i += 1) await Promise.resolve()
}

/** The refetch interval the engine handed the (stubbed) session query. */
const interval = {
  get value() {
    return stubs.interval?.value
  },
}

beforeEach(() => {
  setActivePinia(createPinia())
  vi.useFakeTimers()
  stubs.log = []
  for (const [name, fn] of [
    ['adjust', stubs.adjust],
    ['undo', stubs.undo],
    ['finish', stubs.finish],
  ] as const) {
    fn.mockReset().mockImplementation(() => {
      stubs.log.push(name)
      return Promise.resolve({})
    })
  }
})

afterEach(() => {
  vi.useRealTimers()
  vi.unstubAllGlobals()
})

describe('useLifeSession live-game writes', () => {
  it('refreshes an idle active game when devices are on', async () => {
    setup()
    await settle()
    expect(interval.value).toBe(LIVE_REFRESH_MS)
  })

  it('a tap holds the refresh off while pending and cancels reads before committing', async () => {
    const engine = setup()
    await settle()
    const write = deferred()
    stubs.adjust.mockImplementation(() => {
      stubs.log.push('adjust')
      return write.promise
    })
    engine.bump(1, -1)
    await settle()
    expect(interval.value).toBe(false)
    vi.advanceTimersByTime(COMMIT_DELAY_MS)
    await settle()
    expect(stubs.log).toEqual([`cancel ${JSON.stringify(KEY)}`, 'adjust'])
    expect(interval.value).toBe(false)
    write.resolve({})
    await settle()
    expect(interval.value).toBe(LIVE_REFRESH_MS)
  })

  for (const [name, run] of [
    ['setLife', (e: ReturnType<typeof useLifeSession>) => e.setLife(1, 20)],
    ['undoEvent', (e: ReturnType<typeof useLifeSession>) => e.undoEvent(3)],
    ['finishGame', (e: ReturnType<typeof useLifeSession>) => e.finishGame(null)],
  ] as const) {
    it(`${name} cancels reads first and holds the refresh off until it settles`, async () => {
      const engine = setup()
      await settle()
      const write = deferred()
      const mutation = { setLife: 'adjust', undoEvent: 'undo', finishGame: 'finish' }[name]
      const fn = { adjust: stubs.adjust, undo: stubs.undo, finish: stubs.finish }[mutation]!
      fn.mockImplementation(() => {
        stubs.log.push(mutation)
        return write.promise
      })
      const done = run(engine)
      await settle()
      expect(stubs.log).toEqual([`cancel ${JSON.stringify(KEY)}`, mutation])
      expect(interval.value).toBe(false)
      write.resolve({})
      await done
      await settle()
      expect(interval.value).toBe(LIVE_REFRESH_MS)
    })
  }
})

describe('useLifeSession focus mode', () => {
  /** Whether the screen matches the engine's "phone or tablet" query. */
  function onTableDevice(matches: boolean) {
    vi.stubGlobal('matchMedia', () => ({ matches }))
  }

  it('opens a running game full screen on a phone or tablet, hiding the site chrome', () => {
    onTableDevice(true)
    const engine = setup()
    expect(engine.focused.value).toBe(true)
    expect(useShellStore().fullViewport).toBe(true)
  })

  it('leaves it to the toggle on a desktop', async () => {
    onTableDevice(false)
    const engine = setup()
    expect(engine.focused.value).toBe(false)
    engine.focused.value = true
    await settle()
    expect(useShellStore().fullViewport).toBe(true)
  })

  it('stays out once left, and ends with the game', async () => {
    onTableDevice(true)
    const engine = setup()
    engine.focused.value = false
    await settle()
    expect(engine.focused.value).toBe(false)
    expect(useShellStore().fullViewport).toBe(false)

    engine.focused.value = true
    stubs.data!.value.session.status = 'finished'
    await settle()
    expect(engine.focused.value).toBe(false)
    expect(useShellStore().fullViewport).toBe(false)
  })
})
