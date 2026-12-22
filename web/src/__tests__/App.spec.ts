import { beforeEach, describe, it, expect, vi } from 'vitest'

import { flushPromises, mount } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { defineComponent, h, nextTick } from 'vue'
import { createMemoryHistory, createRouter } from 'vue-router'
import type { PublicConfig, User } from '@/lib/api'

const apiMocks = vi.hoisted(() => ({
  getConfig: vi.fn<() => Promise<PublicConfig>>(),
}))

vi.mock('@/lib/api', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/api')>()),
  getConfig: apiMocks.getConfig,
}))

import App from '../App.vue'
import { announceMaintenance } from '@/lib/maintenance'
import { useAuthedQuery } from '@/lib/queries'
import { useAuthStore } from '@/stores/auth'
import { usePlayRoomStore } from '@/stores/playRoom'
import { useShellStore } from '@/stores/shell'

function makeRouter() {
  return createRouter({
    history: createMemoryHistory(),
    routes: [
      { path: '/', component: { template: '<div />' } },
      { path: '/login', component: { template: '<div />' } },
      { path: '/register', component: { template: '<div />' } },
    ],
  })
}

describe('App', () => {
  beforeEach(() => {
    apiMocks.getConfig.mockReset().mockResolvedValue({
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
    })
  })

  it('renders the app shell with the TCGLense brand', async () => {
    const pinia = createPinia()
    const router = makeRouter()
    router.push('/')
    await router.isReady()

    const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    const wrapper = mount(App, {
      global: {
        plugins: [pinia, router, [VueQueryPlugin, { queryClient }]],
      },
    })

    expect(wrapper.text()).toContain('TCGLense')
    wrapper.unmount()
  })

  it('swaps the sidebar for the tab bar below md, never showing both', async () => {
    const router = makeRouter()
    router.push('/')
    await router.isReady()
    const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    const wrapper = mount(App, {
      global: {
        plugins: [createPinia(), router, [VueQueryPlugin, { queryClient }]],
      },
    })

    const sidebar = wrapper.get('nav[aria-label="Main navigation"]').element.closest('.border-r')!
    expect([...sidebar.classList]).toEqual(expect.arrayContaining(['hidden', 'md:block']))
    const tabBar = wrapper.get('[data-app-tab-bar]')
    expect(tabBar.classes()).toContain('md:hidden')
    expect(tabBar.classes()).not.toContain('hidden')
    wrapper.unmount()
  })

  it('hides every bar while a game is on the full-screen table', async () => {
    const pinia = createPinia()
    setActivePinia(pinia)
    const router = createRouter({
      history: createMemoryHistory(),
      routes: [
        { path: '/', component: { template: '<div />' } },
        { path: '/table', name: 'play-room', component: { template: '<div />' } },
      ],
    })
    await router.push('/table')
    const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    const wrapper = mount(App, {
      global: { plugins: [pinia, router, [VueQueryPlugin, { queryClient }]] },
    })
    // The room's lobby keeps the chrome; only the table takes the viewport.
    expect(wrapper.find('[data-app-tab-bar]').exists()).toBe(true)

    vi.spyOn(usePlayRoomStore(), 'hasTable', 'get').mockReturnValue(true)
    await router.push('/')
    await router.push('/table')
    for (const chrome of ['header', 'footer', 'nav', '[data-app-tab-bar]']) {
      expect(wrapper.find(chrome).exists()).toBe(false)
    }
    wrapper.unmount()
  })

  it('hides every bar while a page holds the full viewport, and brings them back', async () => {
    const pinia = createPinia()
    setActivePinia(pinia)
    const router = makeRouter()
    await router.push('/')
    const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    const wrapper = mount(App, {
      global: { plugins: [pinia, router, [VueQueryPlugin, { queryClient }]] },
    })
    const chrome = ['header', 'footer', 'nav', '[data-app-tab-bar]']

    useShellStore().claim()
    await nextTick()
    for (const part of chrome) expect(wrapper.find(part).exists()).toBe(false)

    useShellStore().release()
    await nextTick()
    for (const part of chrome) expect(wrapper.find(part).exists()).toBe(true)
    wrapper.unmount()
  })

  it('offers a skip link to the page first in the tab order, and none without chrome', async () => {
    const pinia = createPinia()
    setActivePinia(pinia)
    const router = makeRouter()
    await router.push('/')
    const wrapper = mount(App, {
      attachTo: document.body,
      global: { plugins: [pinia, router, [VueQueryPlugin, { queryClient: new QueryClient() }]] },
    })
    const skip = wrapper.get('a, button, input')
    expect(skip.text()).toBe('Skip to content')
    expect(skip.attributes('href')).toBe(`#${wrapper.get('main').attributes('id')}`)

    await skip.trigger('click')
    expect(document.activeElement).toBe(wrapper.get('main').element)
    expect(router.currentRoute.value.hash).toBe('')

    useShellStore().claim()
    await nextTick()
    expect(wrapper.text()).not.toContain('Skip to content')
    wrapper.unmount()
  })

  it('remounts the page when another account replaces this one, and only then', async () => {
    const pinia = createPinia()
    setActivePinia(pinia)
    const auth = useAuthStore()
    const user = (id: number): User => ({
      id,
      email: `${id}@example.com`,
      created_at: '2026-07-15T00:00:00Z',
      username: null,
      discriminator: null,
      handle: null,
      currency: 'USD',
      accent: 'pink',
    })
    // What one account's page reads: the answer names whoever is signed in when it is fetched.
    const mounted = vi.fn<() => void>()
    const Library = defineComponent({
      setup() {
        mounted()
        const options = {
          queryKey: ['collection', 'mtg'],
          queryFn: (token: string) => Promise.resolve(`cards of ${token}`),
        }
        const query = useAuthedQuery<string>(options)
        return () => h('p', { id: 'library' }, query.data.value)
      },
    })
    const router = createRouter({
      history: createMemoryHistory(),
      routes: [{ path: '/', component: Library }],
    })
    await router.push('/')
    auth.accessToken = 'A'
    const wrapper = mount(App, {
      global: { plugins: [pinia, router, [VueQueryPlugin, { queryClient: new QueryClient() }]] },
    })
    await flushPromises()

    auth.user = user(1) // the boot restore lands
    await flushPromises()
    auth.accessToken = 'A2' // a token refresh of the same account
    auth.user = user(1)
    await flushPromises()
    expect(mounted).toHaveBeenCalledTimes(1)
    expect(wrapper.get('#library').text()).toBe('cards of A')

    auth.accessToken = 'B'
    auth.user = user(2)
    await flushPromises()
    expect(mounted).toHaveBeenCalledTimes(2)
    expect(wrapper.get('#library').text()).toBe('cards of B')
    wrapper.unmount()
  })

  it('shows the build-time app version in the footer', async () => {
    const pinia = createPinia()
    const router = makeRouter()
    router.push('/')
    await router.isReady()

    const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    const wrapper = mount(App, {
      global: {
        plugins: [pinia, router, [VueQueryPlugin, { queryClient }]],
      },
    })

    // Injected from package.json via the vite.config.ts `define` (issue #250).
    expect(wrapper.text()).toMatch(/v\d+\.\d+\.\d+/)
    wrapper.unmount()
  })

  it('places the signed-in currency shortcut between theme and account controls', async () => {
    const pinia = createPinia()
    setActivePinia(pinia)
    const auth = useAuthStore()
    auth.accessToken = 'access-token'
    auth.user = {
      id: 1,
      email: 'currency@example.com',
      created_at: '2026-07-15T00:00:00Z',
      username: null,
      discriminator: null,
      handle: null,
      currency: 'USD',
      accent: 'pink',
    }
    const router = makeRouter()
    router.push('/')
    await router.isReady()
    const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    const wrapper = mount(App, {
      global: { plugins: [pinia, router, [VueQueryPlugin, { queryClient }]] },
    })

    const shellText = wrapper.text()
    const theme = shellText.indexOf('Toggle theme')
    const currency = shellText.indexOf('Display currency: USD')
    const account = shellText.indexOf('Account menu')
    expect(theme).toBeGreaterThanOrEqual(0)
    expect(currency).toBeGreaterThan(theme)
    expect(account).toBeGreaterThan(currency)
    wrapper.unmount()
  })

  it('replaces a cached app shell when runtime config reports maintenance', async () => {
    apiMocks.getConfig.mockResolvedValueOnce({
      maintenance_mode: true,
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
    })
    const router = makeRouter()
    await router.push('/')
    const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    const wrapper = mount(App, {
      global: {
        plugins: [createPinia(), router, [VueQueryPlugin, { queryClient }]],
      },
    })
    await flushPromises()

    expect(wrapper.text()).toContain('Maintenance in progress')
    expect(wrapper.text()).toContain('Your collection and account data are safe.')
    expect(wrapper.text()).not.toMatch(/v\d+\.\d+\.\d+/)
    wrapper.unmount()
  })

  it('switches an already-open app after an API maintenance response', async () => {
    const router = makeRouter()
    await router.push('/')
    const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    const wrapper = mount(App, {
      global: {
        plugins: [createPinia(), router, [VueQueryPlugin, { queryClient }]],
      },
    })
    await flushPromises()
    expect(wrapper.text()).not.toContain('Maintenance in progress')

    announceMaintenance()
    await nextTick()

    expect(wrapper.text()).toContain('Maintenance in progress')
    wrapper.unmount()
  })
})
