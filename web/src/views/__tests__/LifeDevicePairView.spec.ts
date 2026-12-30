import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { flushPromises, mount } from '@vue/test-utils'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { createMemoryHistory, createRouter } from 'vue-router'
import * as api from '@/lib/api'
import LifeDevicePairView from '../LifeDevicePairView.vue'
import LifeDevicesView from '../LifeDevicesView.vue'

vi.mock('@/lib/api', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/api')>()),
  previewLifeDevicePairing: vi.fn<typeof import('@/lib/api').previewLifeDevicePairing>(),
  listLifeDevices: vi.fn<typeof import('@/lib/api').listLifeDevices>(),
}))
vi.mock('@/stores/auth', () => ({
  useAuthStore: () => ({
    isAuthenticated: true,
    authFetch: (call: (token: string) => Promise<unknown>) => call('token'),
  }),
}))

type Flags = { life_devices_enabled: boolean; print_assistant_voice_enabled: boolean }

async function mountView(
  view: typeof LifeDevicePairView | typeof LifeDevicesView,
  path: string,
  flags: Flags,
) {
  const router = createRouter({
    history: createMemoryHistory(),
    routes: ['/life-devices', '/life-devices/pair', '/integrations'].map((route) => ({
      path: route,
      component: { template: '<div />' },
    })),
  })
  await router.push(path)
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false, refetchOnMount: false } },
  })
  queryClient.setQueryData(['public-config'], flags)
  const wrapper = mount(view, {
    global: { plugins: [router, [VueQueryPlugin, { queryClient }]] },
  })
  await flushPromises()
  return wrapper.text().replace(/\s+/g, ' ')
}

const pairPage = (flags: Flags) =>
  mountView(LifeDevicePairView, '/life-devices/pair?code=ABCD-EFGH', flags)

describe('what a life counter may do', () => {
  beforeEach(() => {
    vi.mocked(api.previewLifeDevicePairing).mockResolvedValue({
      model: 'jc3636k718c',
      firmware: '0.2.0',
      created_at: '2026-12-29T10:00:00Z',
      expires_at: '2026-12-29T10:10:00Z',
    })
    vi.mocked(api.listLifeDevices).mockResolvedValue({ devices: [] })
  })

  it('is asked with voice clips and printing named where the server can print by voice', async () => {
    const text = await pairPage({
      life_devices_enabled: true,
      print_assistant_voice_enabled: true,
    })
    expect(text).toContain('change life totals in them. It can also take a spoken print request.')
    expect(text).toContain('voice clip goes to ElevenLabs to be transcribed')
    expect(text).toContain("prints on your printers after it's confirmed on the counter")
    expect(text).toContain('print anything else. If someone sent you this link')
    expect(text).not.toContain('nothing else: it')
  })

  it('stays games only where it can not', async () => {
    const text = await pairPage({
      life_devices_enabled: true,
      print_assistant_voice_enabled: false,
    })
    expect(text).toContain(
      "change life totals in them — and nothing else: it can't see your collection, decks or account details. If someone",
    )
    expect(text).not.toContain('voice')
    expect(text).not.toContain('printers')
  })

  it('is said on the devices page too, for counters paired before', async () => {
    const page = (voice: boolean) =>
      mountView(LifeDevicesView, '/life-devices', {
        life_devices_enabled: true,
        print_assistant_voice_enabled: voice,
      })
    expect(await page(true)).toContain('spoken print request')
    expect(await page(false)).not.toContain('spoken print request')
  })
})
