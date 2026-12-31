import { beforeEach, describe, expect, it, vi } from 'vitest'
import { defineComponent, h, nextTick, reactive, ref } from 'vue'
import { flushPromises, mount } from '@vue/test-utils'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import type { Printer, SlipRequest } from '@/lib/api'

// The print button keys off `usePrinters().hasPrinters`, which must never spend a request on a
// server without printers (the routes 404 there) or for a signed-out visitor. These pin both
// gates against a real QueryClient with the network stubbed.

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
  listPrinters: vi.fn<(...args: unknown[]) => Promise<unknown>>(),
  previewSlip: vi.fn<(...args: unknown[]) => Promise<unknown>>(),
  printSlip: vi.fn<(...args: unknown[]) => Promise<unknown>>(),
  getConfig: vi.fn<(...args: unknown[]) => Promise<unknown>>(),
}))
vi.mock('@/lib/api/printers', async (importOriginal) => ({
  ...(await importOriginal<object>()),
  listPrinters: api.listPrinters,
  previewSlip: api.previewSlip,
  printSlip: api.printSlip,
}))
vi.mock('@/lib/api/config', async (importOriginal) => ({
  ...(await importOriginal<object>()),
  getConfig: api.getConfig,
}))

const { usePrinters, usePrintSlipMutation, useSlipPreviewQuery } =
  await import('@/composables/printerQueries')

const PRINTER: Printer = {
  id: 1,
  name: 'Desk',
  model: 'atom-printer',
  firmware: '0.1.0',
  created_at: '2026-12-01T00:00:00Z',
  last_seen_at: null,
  online: false,
}

function withQueryClient<T>(qc: QueryClient, setup: () => T): T {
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

function config(printersEnabled: boolean | undefined) {
  return printersEnabled === undefined
    ? { maintenance_mode: false }
    : { maintenance_mode: false, printers_enabled: printersEnabled }
}

let qc: QueryClient
beforeEach(() => {
  qc = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  auth.signedIn = true
  api.listPrinters.mockReset().mockResolvedValue({ printers: [PRINTER] })
  api.getConfig.mockReset()
  api.previewSlip.mockReset().mockResolvedValue({ title: 'x' })
  api.printSlip.mockReset().mockResolvedValue({ job: { id: 1 } })
})

describe('usePrinters', () => {
  it('lists printers when the feature is on and the user is signed in', async () => {
    api.getConfig.mockResolvedValue(config(true))
    const { hasPrinters, printers } = withQueryClient(qc, () => usePrinters())
    await flushPromises()
    expect(api.listPrinters).toHaveBeenCalledTimes(1)
    expect(printers.value).toEqual([PRINTER])
    expect(hasPrinters.value).toBe(true)
  })

  it('never asks when the server has printers off', async () => {
    api.getConfig.mockResolvedValue(config(false))
    const { hasPrinters } = withQueryClient(qc, () => usePrinters())
    await flushPromises()
    expect(api.listPrinters).not.toHaveBeenCalled()
    expect(hasPrinters.value).toBe(false)
  })

  it('never asks on an older config without the flag', async () => {
    api.getConfig.mockResolvedValue(config(undefined))
    withQueryClient(qc, () => usePrinters())
    await flushPromises()
    expect(api.listPrinters).not.toHaveBeenCalled()
  })

  it('never asks while signed out', async () => {
    auth.signedIn = false
    api.getConfig.mockResolvedValue(config(true))
    const { hasPrinters } = withQueryClient(qc, () => usePrinters())
    await flushPromises()
    await nextTick()
    expect(api.listPrinters).not.toHaveBeenCalled()
    expect(hasPrinters.value).toBe(false)
  })

  it('is false with no paired printer', async () => {
    api.getConfig.mockResolvedValue(config(true))
    api.listPrinters.mockResolvedValue({ printers: [] })
    const { hasPrinters } = withQueryClient(qc, () => usePrinters())
    await flushPromises()
    expect(hasPrinters.value).toBe(false)
  })
})

describe('useSlipPreviewQuery', () => {
  it('keys on the spec, asks only for a spec and only while open', async () => {
    api.getConfig.mockResolvedValue(config(true))
    const spec = ref<SlipRequest | null>(null)
    const open = ref(false)
    withQueryClient(qc, () => useSlipPreviewQuery(spec, open))
    await flushPromises()
    spec.value = { helper: 'monarch' }
    await flushPromises()
    expect(api.previewSlip).not.toHaveBeenCalled()

    open.value = true
    await flushPromises()
    expect(api.previewSlip).toHaveBeenCalledWith('token', { helper: 'monarch' })
    expect(qc.getQueryData(['printers', 'slip-preview', { helper: 'monarch' }])).toEqual({
      title: 'x',
    })

    // A new spec is a new key (and a fetch); clearing it asks for nothing.
    spec.value = { custom: { name: 'Beast' } }
    await flushPromises()
    expect(api.previewSlip).toHaveBeenLastCalledWith('token', { custom: { name: 'Beast' } })
    spec.value = null
    await flushPromises()
    expect(api.previewSlip).toHaveBeenCalledTimes(2)
  })

  it('asks again for a render whose art was missing, and only for that', async () => {
    api.getConfig.mockResolvedValue(config(true))
    for (const [missing_art, calls] of [
      [1, 2],
      [0, 1],
    ]) {
      api.previewSlip.mockReset().mockResolvedValue({ title: 'x', render: { missing_art } })
      const spec = ref<SlipRequest | null>({ custom: { name: `Beast ${missing_art}` } })
      const open = ref(true)
      withQueryClient(qc, () => useSlipPreviewQuery(spec, open))
      await flushPromises()
      open.value = false
      await flushPromises()
      open.value = true
      await flushPromises()
      expect(api.previewSlip).toHaveBeenCalledTimes(calls!)
    }
  })

  it('never asks when the server has printers off', async () => {
    api.getConfig.mockResolvedValue(config(false))
    withQueryClient(qc, () => useSlipPreviewQuery(ref({ helper: 'ring' }), ref(true)))
    await flushPromises()
    expect(api.previewSlip).not.toHaveBeenCalled()
  })
})

describe('useSlipPreviewQuery placeholder data', () => {
  // Hold every preview after the first, so the next spec's render stays pending.
  function holdNext() {
    api.previewSlip.mockImplementation(() => new Promise(() => {}))
  }

  async function startAt(first: SlipRequest) {
    api.getConfig.mockResolvedValue(config(true))
    api.previewSlip.mockResolvedValueOnce({ title: 'first' })
    const spec = ref<SlipRequest | null>(first)
    const query = withQueryClient(qc, () => useSlipPreviewQuery(spec, ref(true)))
    await flushPromises()
    expect(query.data.value).toEqual({ title: 'first' })
    holdNext()
    return { spec, query }
  }

  it('keeps the last custom raster on screen while the next custom token renders', async () => {
    const { spec, query } = await startAt({ custom: { name: 'Beast' } })
    spec.value = { custom: { name: 'Bear' } }
    await flushPromises()
    expect(query.isFetching.value).toBe(true)
    expect(query.data.value).toEqual({ title: 'first' })
    expect(query.isPlaceholderData.value).toBe(true)
  })

  it('shows nothing from a custom token under a helper', async () => {
    const { spec, query } = await startAt({ custom: { name: 'Beast' } })
    spec.value = { helper: 'monarch' }
    await flushPromises()
    expect(query.isFetching.value).toBe(true)
    expect(query.data.value).toBeUndefined()
    expect(query.isPlaceholderData.value).toBe(false)
  })

  it('shows nothing from a helper under the custom token', async () => {
    const { spec, query } = await startAt({ helper: 'monarch' })
    spec.value = { custom: { name: 'Beast' } }
    await flushPromises()
    expect(query.isFetching.value).toBe(true)
    expect(query.data.value).toBeUndefined()
  })
})

describe('usePrintSlipMutation', () => {
  it('sends the slip with its copies and refreshes that printer’s jobs', async () => {
    api.getConfig.mockResolvedValue(config(true))
    const invalidate = vi.spyOn(qc, 'invalidateQueries')
    const print = withQueryClient(qc, () => usePrintSlipMutation())
    await print.mutateAsync({ printerId: 3, slip: { custom: { name: 'Beast' } }, copies: 2 })
    expect(api.printSlip).toHaveBeenCalledWith('token', 3, {
      custom: { name: 'Beast' },
      copies: 2,
    })
    expect(invalidate).toHaveBeenCalledWith({ queryKey: ['printers', 3, 'jobs'] })
  })
})
