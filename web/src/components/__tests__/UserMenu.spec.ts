import { describe, it, expect } from 'vitest'

import { mount } from '@vue/test-utils'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { createPinia, setActivePinia } from 'pinia'
import { createMemoryHistory, createRouter } from 'vue-router'
import UserMenu from '../UserMenu.vue'
import { useAuthStore } from '@/stores/auth'

function makeRouter() {
  return createRouter({
    history: createMemoryHistory(),
    routes: [
      { path: '/', component: { template: '<div />' } },
      { path: '/login', component: { template: '<div />' } },
      { path: '/profile', component: { template: '<div />' } },
      { path: '/integrations', component: { template: '<div />' } },
      { path: '/alerts', component: { template: '<div />' } },
      { path: '/settings', component: { template: '<div />' } },
      { path: '/printers', component: { template: '<div />' } },
    ],
  })
}

// The public config the menu reads `printers_enabled` from, seeded so no request is made.
interface DeviceFlags {
  printersEnabled?: boolean
  lifeDevicesEnabled?: boolean
  cardDisplaysEnabled?: boolean
}

function publicConfig(flags: DeviceFlags) {
  return {
    maintenance_mode: false,
    turnstile_site_key: null,
    signups_enabled: true,
    signups_disabled_message: null,
    alerts_email_enabled: false,
    oauth_enabled: false,
    mcp_enabled: false,
    mcp_url: null,
    printers_enabled: flags.printersEnabled ?? false,
    life_devices_enabled: flags.lifeDevicesEnabled ?? false,
    card_displays_enabled: flags.cardDisplaysEnabled ?? false,
  }
}

async function mountMenu(flags: DeviceFlags = {}) {
  const pinia = createPinia()
  setActivePinia(pinia)
  const router = makeRouter()
  router.push('/')
  await router.isReady()
  const queryClient = new QueryClient()
  queryClient.setQueryData(['public-config'], publicConfig(flags))
  const wrapper = mount(UserMenu, {
    global: { plugins: [pinia, router, [VueQueryPlugin, { queryClient }]] },
  })
  return { wrapper, store: useAuthStore() }
}

const SIGNED_IN_USER = {
  id: 1,
  email: 'ash@pallet.town',
  created_at: '2026-01-01T00:00:00Z',
  username: 'Ash',
  discriminator: 7,
  handle: 'Ash-0007',
  currency: 'USD',
  accent: 'pink',
} as const

describe('UserMenu', () => {
  it('shows a neutral placeholder while the session is unresolved', async () => {
    // Default store: session not yet resolved and no token — render neither the Sign-in
    // link nor the account menu, so we don't flash "Sign in" at an about-to-resolve user.
    const { wrapper } = await mountMenu()
    expect(wrapper.find('a[href^="/login"]').exists()).toBe(false)
    expect(wrapper.find('[data-slot="skeleton"]').exists()).toBe(true)
  })

  it('shows a login link once resolved signed out', async () => {
    const { wrapper, store } = await mountMenu()
    store.sessionResolved = true
    await wrapper.vm.$nextTick()
    // The link carries a ?redirect= back to the current route (here, "/").
    const link = wrapper.find('a[href^="/login"]')
    expect(link.exists()).toBe(true)
    expect(wrapper.text()).toContain('Sign in')
  })

  it('shows the account trigger, not a login link, when signed in', async () => {
    const { wrapper, store } = await mountMenu()
    store.accessToken = 'token'
    store.user = {
      id: 1,
      email: 'ash@pallet.town',
      created_at: '2026-01-01T00:00:00Z',
      username: 'Ash',
      discriminator: 7,
      handle: 'Ash-0007',
      currency: 'USD',
      accent: 'pink',
    }
    await wrapper.vm.$nextTick()

    expect(wrapper.find('a[href^="/login"]').exists()).toBe(false)
    // The trigger is icon-only now (#396) — no visible username/email label, just the
    // screen-reader label naming the control.
    expect(wrapper.text()).not.toContain('Ash')
    expect(wrapper.text()).not.toContain('ash@pallet.town')
    expect(wrapper.find('.sr-only').text()).toBe('Account menu')
  })

  it('lists the account pages, API & apps between Profile and Alerts', async () => {
    const { wrapper, store } = await mountMenu()
    store.accessToken = 'token'
    store.user = {
      id: 1,
      email: 'ash@pallet.town',
      created_at: '2026-01-01T00:00:00Z',
      username: 'Ash',
      discriminator: 7,
      handle: 'Ash-0007',
      currency: 'USD',
      accent: 'pink',
    }
    await wrapper.vm.$nextTick()
    await wrapper.find('button').trigger('click')
    await wrapper.vm.$nextTick()

    const links = wrapper.findAll('a').map((a) => [a.attributes('href'), a.text()])
    expect(links).toEqual([
      ['/profile', 'Profile'],
      ['/integrations', 'API & apps'],
      ['/alerts', 'Alerts'],
      ['/settings', 'Settings'],
    ])
  })

  it('links the printers page only when the server has printers enabled', async () => {
    const { wrapper, store } = await mountMenu({ printersEnabled: true })
    store.accessToken = 'token'
    store.user = { ...SIGNED_IN_USER }
    await wrapper.vm.$nextTick()
    await wrapper.find('button').trigger('click')
    await wrapper.vm.$nextTick()

    const links = wrapper.findAll('a').map((a) => [a.attributes('href'), a.text()])
    expect(links).toEqual([
      ['/profile', 'Profile'],
      ['/integrations', 'API & apps'],
      ['/alerts', 'Alerts'],
      ['/printers', 'Printers'],
      ['/settings', 'Settings'],
    ])
  })

  it('links the life-counter devices page only when the server has them enabled', async () => {
    const { wrapper, store } = await mountMenu({ lifeDevicesEnabled: true })
    store.accessToken = 'token'
    store.user = { ...SIGNED_IN_USER }
    await wrapper.vm.$nextTick()
    await wrapper.find('button').trigger('click')
    await wrapper.vm.$nextTick()

    const links = wrapper.findAll('a').map((a) => [a.attributes('href'), a.text()])
    expect(links).toEqual([
      ['/profile', 'Profile'],
      ['/integrations', 'API & apps'],
      ['/alerts', 'Alerts'],
      ['/life-devices', 'Life counters'],
      ['/settings', 'Settings'],
    ])
  })

  it('links the card displays page only when the server has them enabled', async () => {
    const { wrapper, store } = await mountMenu({ cardDisplaysEnabled: true })
    store.accessToken = 'token'
    store.user = { ...SIGNED_IN_USER }
    await wrapper.vm.$nextTick()
    await wrapper.find('button').trigger('click')
    await wrapper.vm.$nextTick()

    const links = wrapper.findAll('a').map((a) => [a.attributes('href'), a.text()])
    expect(links).toEqual([
      ['/profile', 'Profile'],
      ['/integrations', 'API & apps'],
      ['/alerts', 'Alerts'],
      ['/card-displays', 'Card displays'],
      ['/settings', 'Settings'],
    ])
  })
})
