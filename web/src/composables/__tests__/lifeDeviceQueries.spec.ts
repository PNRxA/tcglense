import { beforeEach, describe, expect, it, vi } from 'vitest'
import { defineComponent, h, nextTick, reactive } from 'vue'
import { flushPromises, mount } from '@vue/test-utils'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import type { LifeDevice } from '@/lib/api'

// The printers' twin (`printerQueries.spec.ts`): the life-counter device list must never spend
// a request on a server without the feature (the routes 404 there) or for a signed-out visitor.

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
  listLifeDevices: vi.fn<(...args: unknown[]) => Promise<unknown>>(),
  previewLifeDevicePairing: vi.fn<(...args: unknown[]) => Promise<unknown>>(),
  getConfig: vi.fn<(...args: unknown[]) => Promise<unknown>>(),
}))
vi.mock('@/lib/api/lifeDevices', async (importOriginal) => ({
  ...(await importOriginal<object>()),
  listLifeDevices: api.listLifeDevices,
  previewLifeDevicePairing: api.previewLifeDevicePairing,
}))
vi.mock('@/lib/api/config', async (importOriginal) => ({
  ...(await importOriginal<object>()),
  getConfig: api.getConfig,
}))

const { useLifeDevices, useLifeDevicePairingPreviewQuery } =
  await import('@/composables/lifeDeviceQueries')

const DEVICE: LifeDevice = {
  id: 1,
  name: 'Kitchen table',
  model: 'm5dial',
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

function config(enabled: boolean | undefined) {
  return enabled === undefined
    ? { maintenance_mode: false }
    : { maintenance_mode: false, life_devices_enabled: enabled }
}

let qc: QueryClient
beforeEach(() => {
  qc = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  auth.signedIn = true
  api.listLifeDevices.mockReset().mockResolvedValue({ devices: [DEVICE] })
  api.previewLifeDevicePairing.mockReset().mockResolvedValue({
    model: 'm5dial',
    firmware: '0.1.0',
    created_at: '2026-12-01T00:00:00Z',
    expires_at: '2026-12-01T00:10:00Z',
  })
  api.getConfig.mockReset()
})

describe('useLifeDevices', () => {
  it('lists devices when the feature is on and the user is signed in', async () => {
    api.getConfig.mockResolvedValue(config(true))
    const { devices, lifeDevicesEnabled } = withQueryClient(qc, () => useLifeDevices())
    await flushPromises()
    expect(api.listLifeDevices).toHaveBeenCalledTimes(1)
    expect(devices.value).toEqual([DEVICE])
    expect(lifeDevicesEnabled.value).toBe(true)
  })

  it('never asks when the server has life devices off', async () => {
    api.getConfig.mockResolvedValue(config(false))
    const { devices } = withQueryClient(qc, () => useLifeDevices())
    await flushPromises()
    expect(api.listLifeDevices).not.toHaveBeenCalled()
    expect(devices.value).toEqual([])
  })

  it('never asks on an older config without the flag', async () => {
    api.getConfig.mockResolvedValue(config(undefined))
    withQueryClient(qc, () => useLifeDevices())
    await flushPromises()
    expect(api.listLifeDevices).not.toHaveBeenCalled()
  })

  it('never asks while signed out', async () => {
    auth.signedIn = false
    api.getConfig.mockResolvedValue(config(true))
    withQueryClient(qc, () => useLifeDevices())
    await flushPromises()
    await nextTick()
    expect(api.listLifeDevices).not.toHaveBeenCalled()
  })
})

describe('useLifeDevicePairingPreviewQuery', () => {
  it('previews only with the feature on and the caller enabling it', async () => {
    api.getConfig.mockResolvedValue(config(true))
    withQueryClient(qc, () => useLifeDevicePairingPreviewQuery('ABCD-EFGH', true))
    await flushPromises()
    expect(api.previewLifeDevicePairing).toHaveBeenCalledWith('token', 'ABCD-EFGH')
  })

  it('never previews with the feature off', async () => {
    api.getConfig.mockResolvedValue(config(false))
    withQueryClient(qc, () => useLifeDevicePairingPreviewQuery('ABCD-EFGH', true))
    await flushPromises()
    expect(api.previewLifeDevicePairing).not.toHaveBeenCalled()
  })

  it('never previews while the caller holds it off', async () => {
    api.getConfig.mockResolvedValue(config(true))
    withQueryClient(qc, () => useLifeDevicePairingPreviewQuery('ABCD-EFGH', false))
    await flushPromises()
    expect(api.previewLifeDevicePairing).not.toHaveBeenCalled()
  })
})
