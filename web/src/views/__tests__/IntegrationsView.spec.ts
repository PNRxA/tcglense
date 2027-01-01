import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { mount } from '@vue/test-utils'
import { describe, expect, it } from 'vitest'
import { createMemoryHistory, createRouter } from 'vue-router'
import type { PublicConfig } from '@/lib/api/generated'
import IntegrationsView from '../IntegrationsView.vue'

type DeviceFlags = Partial<
  Pick<PublicConfig, 'printers_enabled' | 'life_devices_enabled' | 'card_displays_enabled'>
>

async function mountView(flags: DeviceFlags = {}) {
  const page = { template: '<div />' }
  const router = createRouter({
    history: createMemoryHistory(),
    routes: ['/integrations', '/printers', '/life-devices', '/card-displays'].map((path) => ({
      path,
      component: page,
    })),
  })
  await router.push('/integrations')
  const queryClient = new QueryClient({
    defaultOptions: { queries: { refetchOnMount: false } },
  })
  const config: PublicConfig = {
    maintenance_mode: false,
    turnstile_site_key: null,
    public_site_url: null,
    min_app_version: null,
    app_auth_redirect_uris: [],
    signups_enabled: true,
    signups_disabled_message: null,
    alerts_email_enabled: false,
    oauth_enabled: false,
    mcp_enabled: false,
    mcp_url: null,
    printers_enabled: false,
    life_devices_enabled: false,
    card_displays_enabled: false,
    life_voice_print_enabled: false,
    ...flags,
  }
  queryClient.setQueryData(['public-config'], config)
  return mount(IntegrationsView, {
    global: {
      plugins: [router, [VueQueryPlugin, { queryClient }]],
      stubs: { ApiKeysManager: true, ConnectedAppsManager: true },
    },
  })
}

describe('IntegrationsView devices', () => {
  it.each([
    [{ printers_enabled: true }, '/printers', 'Printers'],
    [{ life_devices_enabled: true }, '/life-devices', 'Life counters'],
    [{ card_displays_enabled: true }, '/card-displays', 'Card displays'],
  ] as const)('links only the kind the server runs: %o', async (flags, path, name) => {
    const wrapper = await mountView(flags)
    const links = wrapper.find('[data-test="devices"]').findAll('a')
    expect(links).toHaveLength(1)
    expect(links[0]!.attributes('href')).toBe(path)
    expect(links[0]!.text()).toContain(name)
    expect(wrapper.text()).toContain('your paired devices')
  })

  it('links every kind when all are on', async () => {
    const wrapper = await mountView({
      printers_enabled: true,
      life_devices_enabled: true,
      card_displays_enabled: true,
    })
    const links = wrapper.find('[data-test="devices"]').findAll('a')
    expect(links.map((a) => a.attributes('href'))).toEqual([
      '/printers',
      '/life-devices',
      '/card-displays',
    ])
  })

  it('renders no section and never mentions devices when all are off', async () => {
    const wrapper = await mountView()
    expect(wrapper.find('[data-test="devices"]').exists()).toBe(false)
    expect(wrapper.text().toLowerCase()).not.toContain('device')
    expect(wrapper.text()).toContain('Manage your API keys and the apps connected to your account.')
  })
})
