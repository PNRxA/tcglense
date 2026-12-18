import { beforeEach, describe, expect, it, vi } from 'vitest'
import { defineComponent, h, nextTick, reactive } from 'vue'
import { flushPromises, mount } from '@vue/test-utils'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import type { Printer } from '@/lib/api'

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
  getConfig: vi.fn<(...args: unknown[]) => Promise<unknown>>(),
}))
vi.mock('@/lib/api/printers', async (importOriginal) => ({
  ...(await importOriginal<object>()),
  listPrinters: api.listPrinters,
}))
vi.mock('@/lib/api/config', async (importOriginal) => ({
  ...(await importOriginal<object>()),
  getConfig: api.getConfig,
}))

const { usePrinters } = await import('@/composables/printerQueries')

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
