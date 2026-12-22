import { beforeEach, describe, expect, it, vi } from 'vitest'
import { defineComponent, h, nextTick, reactive, ref } from 'vue'
import { flushPromises, mount } from '@vue/test-utils'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { ApiError, type CardDisplay } from '@/lib/api'
import type { DisplayableCard } from '@/composables/useSendToDisplay'

// The third device kind's queries (never a request with the feature off or signed out) and the
// "Send to display" engine over them, both against a stubbed API client.

const auth = vi.hoisted(() => ({ signedIn: true }))
vi.mock('@/stores/auth', () => ({
  useAuthStore: () =>
    reactive({
      get isAuthenticated() {
        return auth.signedIn
      },
      authFetch: <T>(fn: (token: string) => Promise<T>) => fn('token'),
    }),
}))

const api = vi.hoisted(() => ({
  listCardDisplays: vi.fn<(...args: unknown[]) => Promise<unknown>>(),
  sendDisplayCard: vi.fn<(...args: unknown[]) => Promise<unknown>>(),
  previewDisplayCard: vi.fn<(...args: unknown[]) => Promise<unknown>>(),
  getConfig: vi.fn<(...args: unknown[]) => Promise<unknown>>(),
}))
vi.mock('@/lib/api/cardDisplays', async (importOriginal) => ({
  ...(await importOriginal<object>()),
  listCardDisplays: api.listCardDisplays,
  sendDisplayCard: api.sendDisplayCard,
  previewDisplayCard: api.previewDisplayCard,
}))
vi.mock('@/lib/api/config', async (importOriginal) => ({
  ...(await importOriginal<object>()),
  getConfig: api.getConfig,
}))
const prefs = vi.hoisted(() => ({ lastDisplayId: 0, remember: vi.fn<(id: number) => void>() }))
vi.mock('@/stores/cardDisplayPreferences', () => ({
  useCardDisplayPreferencesStore: () => prefs,
}))

const { displaysPollInterval, useCardDisplays } = await import('@/composables/cardDisplayQueries')
const { useSendToDisplay } = await import('@/composables/useSendToDisplay')

function display(id: number, over: Partial<CardDisplay> = {}): CardDisplay {
  return {
    id,
    name: `Display ${id}`,
    model: 'xteink-x4',
    firmware: '0.1.0',
    created_at: '2026-12-01T00:00:00Z',
    last_seen_at: null,
    online: false,
    panel: null,
    battery_percent: null,
    current: null,
    shown: null,
    ...over,
  }
}

const SINGLE: DisplayableCard = { id: 'opt', name: 'Opt', layout: 'normal', faces: [] }
const DOUBLE: DisplayableCard = {
  id: 'delver',
  name: 'Delver of Secrets // Insectile Aberration',
  layout: 'transform',
  faces: [{ name: 'Delver of Secrets' }, { name: 'Insectile Aberration' }],
}

let qc: QueryClient
function withQueryClient<T>(setup: () => T): T {
  let result!: T
  mount(
    defineComponent({
      setup() {
        result = setup()
        return () => h('div')
      },
    }),
    { global: { plugins: [[VueQueryPlugin, { queryClient: qc }]] } },
  )
  return result
}

beforeEach(() => {
  qc = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  auth.signedIn = true
  prefs.lastDisplayId = 0
  prefs.remember.mockReset()
  api.listCardDisplays.mockReset().mockResolvedValue({ displays: [display(1), display(2)] })
  api.sendDisplayCard.mockReset().mockResolvedValue(display(1))
  api.previewDisplayCard.mockReset().mockResolvedValue({})
  api.getConfig.mockReset().mockResolvedValue({ card_displays_enabled: true })
})

describe('useCardDisplays', () => {
  it('lists displays when the feature is on and the user is signed in', async () => {
    const { displays, hasDisplays } = withQueryClient(() => useCardDisplays())
    expect(hasDisplays.value).toBe(false)
    await flushPromises()
    expect(displays.value.map((d) => d.id)).toEqual([1, 2])
    expect(hasDisplays.value).toBe(true)
  })

  it('never asks with the feature off, on an older config, or signed out', async () => {
    for (const config of [{ card_displays_enabled: false }, {}]) {
      qc.clear()
      api.getConfig.mockResolvedValue(config)
      withQueryClient(() => useCardDisplays())
      await flushPromises()
    }
    qc.clear()
    auth.signedIn = false
    api.getConfig.mockResolvedValue({ card_displays_enabled: true })
    withQueryClient(() => useCardDisplays())
    await flushPromises()
    expect(api.listCardDisplays).not.toHaveBeenCalled()
  })

  it('polls faster only while a display still has a card to pick up', () => {
    const current = { version: 'v1' } as NonNullable<CardDisplay['current']>
    const shown = { version: 'v1', status: 'shown' } as NonNullable<CardDisplay['shown']>
    const idle = displaysPollInterval([display(1), display(2, { current, shown })])
    expect(displaysPollInterval(undefined)).toBe(idle)
    expect(displaysPollInterval([display(1), display(2, { current })])).toBeLessThan(idle)
  })
})

describe('useSendToDisplay', () => {
  async function open(card: DisplayableCard) {
    const isOpen = ref(false)
    const engine = withQueryClient(() =>
      useSendToDisplay(
        () => 'mtg',
        () => card,
        isOpen,
      ),
    )
    isOpen.value = true
    await flushPromises()
    return { engine, isOpen }
  }

  it('previews nothing until opened, then the remembered display', async () => {
    prefs.lastDisplayId = 2
    const { engine } = await open(SINGLE)
    expect(engine.display.value?.id).toBe(2)
    expect(engine.faces.value).toEqual([])
    expect(api.previewDisplayCard).toHaveBeenCalledTimes(1)
    expect(api.previewDisplayCard).toHaveBeenCalledWith(
      'token',
      2,
      expect.objectContaining({ game: 'mtg', cardId: 'opt', face: 0 }),
    )
  })

  it('sends the chosen face to the chosen display once, and remembers it', async () => {
    const { engine } = await open(DOUBLE)
    expect(engine.faces.value.map((f) => f.label)).toEqual([
      'Front — Delver of Secrets',
      'Back — Insectile Aberration',
    ])
    engine.selectedId.value = '2'
    engine.face.value = '1'
    await flushPromises()
    await Promise.all([engine.send(), engine.send()])
    await engine.send()
    expect(api.sendDisplayCard).toHaveBeenCalledTimes(1)
    expect(api.sendDisplayCard).toHaveBeenCalledWith('token', 2, {
      game: 'mtg',
      card_id: 'delver',
      face: 1,
    })
    expect(prefs.remember).toHaveBeenCalledWith(2)
    expect(engine.sent.value).not.toBeNull()

    // Another face is another thing to send.
    engine.face.value = '0'
    await nextTick()
    expect(engine.sent.value).toBeNull()
    expect(engine.canSend.value).toBe(true)
  })

  it.each(['resolved', 'rejected'])(
    'keeps the outcome of a %s send off a choice made since',
    async (outcome) => {
      let settle!: () => void
      const { engine, isOpen } = await open(DOUBLE)
      const changes = [
        () => (engine.selectedId.value = '2'),
        () => (engine.face.value = '1'),
        async () => {
          isOpen.value = false
          await nextTick()
          isOpen.value = true
        },
      ]
      for (const change of changes) {
        api.sendDisplayCard.mockReturnValueOnce(
          new Promise((resolve, reject) => {
            settle = () =>
              outcome === 'resolved' ? resolve(display(1)) : reject(new ApiError('later', 503))
          }),
        )
        const sending = engine.send()
        await flushPromises()
        expect(engine.sending.value).toBe(true)
        await change()
        await nextTick()
        settle()
        await sending
        expect([engine.sent.value, engine.sendError.value]).toEqual([null, null])
        expect(engine.canSend.value).toBe(true)
      }
    },
  )

  it('still says so when the display it sent to is gone from the list', async () => {
    const { engine } = await open(SINGLE)
    api.sendDisplayCard.mockRejectedValueOnce(new ApiError('gone', 404))
    api.listCardDisplays.mockResolvedValue({ displays: [display(2)] })
    await engine.send()
    await flushPromises()
    expect(engine.display.value?.id).toBe(2)
    expect(engine.sendError.value).toMatch(/no longer paired/)
    expect(engine.canSend.value).toBe(true)
  })

  it('blocks a card the server refuses, but not an image unavailable just now', async () => {
    api.previewDisplayCard.mockRejectedValue(new ApiError('no image', 422, 'no_image'))
    const refused = await open(SINGLE)
    expect(refused.engine.canSend.value).toBe(false)
    qc.clear()
    api.previewDisplayCard.mockRejectedValue(new ApiError('later', 503))
    const unavailable = await open(SINGLE)
    expect(unavailable.engine.canSend.value).toBe(true)
  })

  it('words a failed send, allows a retry, and starts over when reopened', async () => {
    api.sendDisplayCard.mockRejectedValueOnce(new ApiError('gone', 404))
    const { engine, isOpen } = await open(DOUBLE)
    engine.face.value = '1'
    await flushPromises()
    await engine.send()
    expect(engine.sendError.value).toMatch(/no longer paired/)
    await engine.send()
    expect(engine.sent.value).not.toBeNull()
    isOpen.value = false
    await nextTick()
    isOpen.value = true
    await nextTick()
    expect([engine.sent.value, engine.face.value]).toEqual([null, '0'])
  })
})
