import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { flushPromises, mount } from '@vue/test-utils'
import { createMemoryHistory, createRouter } from 'vue-router'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { CliAuthorizeArgs } from '@/lib/api'
import type { CliAuthorizeResponse, PublicConfig } from '@/lib/api/generated'

// The page hands a one-time sign-in code to another program, so what matters is where it can go:
// a loopback address (the CLI) or exactly a callback the server lists (the app), and only after a
// click. The API and the navigation seam are mocked.

const mocks = vi.hoisted(() => ({
  authorize: vi.fn<(token: string, args: CliAuthorizeArgs) => Promise<CliAuthorizeResponse>>(),
  config: vi.fn<() => Promise<Partial<PublicConfig>>>(),
  leaveSite: vi.fn<(url: string) => void>(),
}))

vi.mock('@/lib/api', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/api')>()),
  cliAuthorize: mocks.authorize,
  getConfig: mocks.config,
}))
vi.mock('@/lib/externalNavigation', () => ({ leaveSite: mocks.leaveSite }))
vi.mock('@/stores/auth', () => ({
  useAuthStore: () => ({
    isAuthenticated: true,
    user: { email: 'collector@example.com' },
    authFetch: <T>(fn: (token: string) => Promise<T>) => fn('session-token'),
  }),
}))

import CliLoginView from '../CliLoginView.vue'

const APP = 'app.tcglense.mobile:/auth/callback'
const LOOPBACK = 'http://127.0.0.1:4000/callback'
const CHALLENGE = 'a'.repeat(64)

async function mountView(query: Record<string, string>) {
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [
      { path: '/', component: { template: '<div />' } },
      { path: '/cli-login', component: CliLoginView },
    ],
  })
  await router.push({
    path: '/cli-login',
    query: { state: 's t&1', code_challenge: CHALLENGE, ...query },
  })
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  const wrapper = mount(CliLoginView, {
    global: { plugins: [router, [VueQueryPlugin, { queryClient }]] },
  })
  await flushPromises()
  return wrapper
}

beforeEach(() => {
  mocks.authorize.mockReset().mockResolvedValue({ code: 'c0de', expires_in: 300 })
  mocks.config.mockReset().mockResolvedValue({ app_auth_redirect_uris: [APP] })
  mocks.leaveSite.mockReset()
})

describe('CliLoginView', () => {
  it('authorizes the CLI without naming a callback', async () => {
    const wrapper = await mountView({ redirect_uri: LOOPBACK, name: 'laptop' })
    expect(wrapper.text()).toContain('Authorize the CLI')
    expect(wrapper.text()).toContain('laptop')
    expect(mocks.authorize).not.toHaveBeenCalled()

    await wrapper.get('[data-test="authorize"]').trigger('click')
    await flushPromises()
    expect(mocks.authorize).toHaveBeenCalledWith('session-token', {
      code_challenge: CHALLENGE,
      client_name: 'laptop',
    })
    expect(mocks.leaveSite).toHaveBeenCalledExactlyOnceWith(`${LOOPBACK}?code=c0de&state=s+t%261`)
    expect(wrapper.text()).toContain('Returning to the CLI')
  })

  it('does not make the CLI wait for the config', async () => {
    mocks.config.mockReturnValue(new Promise(() => {}))
    const wrapper = await mountView({ redirect_uri: LOOPBACK })
    expect(wrapper.find('[data-test="authorize"]').exists()).toBe(true)
  })

  it('names the app and its callback, and leaves only after a click', async () => {
    // The link's own `name` is whatever the sender typed, so it isn't shown.
    const wrapper = await mountView({ redirect_uri: APP, name: 'Your bank' })
    const text = wrapper.text()
    expect(text).toContain('Sign in to the TCGLense app')
    expect(text).toContain('collector@example.com')
    expect(text).toContain('full access to your account')
    expect(text).not.toContain('Your bank')
    expect(text).not.toContain('CLI')
    expect(wrapper.get('[data-test="app-target"]').text()).toBe('app.tcglense.mobile')
    expect(mocks.authorize).not.toHaveBeenCalled()
    expect(mocks.leaveSite).not.toHaveBeenCalled()

    await wrapper.get('[data-test="authorize"]').trigger('click')
    await flushPromises()
    expect(mocks.authorize).toHaveBeenCalledWith('session-token', {
      code_challenge: CHALLENGE,
      client_name: 'TCGLense app',
      redirect_uri: APP,
    })
    const url = `${APP}?code=c0de&state=s+t%261`
    expect(mocks.leaveSite).toHaveBeenCalledExactlyOnceWith(url)

    // A browser that wouldn't open the app by itself: the same link, on a tap.
    await wrapper.get('[data-test="open-app"]').trigger('click')
    expect(mocks.leaveSite).toHaveBeenLastCalledWith(url)
    expect(mocks.authorize).toHaveBeenCalledTimes(1)
  })

  it('tells the app when the user cancels', async () => {
    const wrapper = await mountView({ redirect_uri: APP })
    await wrapper.get('[data-test="cancel"]').trigger('click')
    expect(mocks.authorize).not.toHaveBeenCalled()
    expect(mocks.leaveSite).toHaveBeenCalledExactlyOnceWith(
      `${APP}?error=access_denied&state=s+t%261`,
    )
  })

  it.each([
    `${APP}/`,
    `${APP}?x=1`,
    'app.other.mobile:/auth/callback',
    'https://evil.example/callback',
    'javascript:alert(1)',
    '',
  ])('offers nothing for the target %j', async (redirect_uri) => {
    const wrapper = await mountView({ redirect_uri })
    expect(wrapper.text()).toContain('Invalid sign-in link')
    expect(wrapper.findAll('button')).toHaveLength(0)
    expect(mocks.leaveSite).not.toHaveBeenCalled()
  })

  it('refuses the app callback on a server without the setting', async () => {
    for (const config of [{ app_auth_redirect_uris: [] }, {}]) {
      mocks.config.mockResolvedValue(config)
      const wrapper = await mountView({ redirect_uri: APP })
      expect(wrapper.text()).toContain('Invalid sign-in link')
      expect(wrapper.text()).not.toContain('TCGLense app')
      wrapper.unmount()
    }
  })

  it('says so when the link could not be checked', async () => {
    mocks.config.mockRejectedValue(new Error('offline'))
    const wrapper = await mountView({ redirect_uri: APP })
    expect(wrapper.text()).toContain('could not be checked')
    expect(wrapper.findAll('button')).toHaveLength(0)
  })

  it('goes nowhere when the server refuses', async () => {
    mocks.authorize.mockRejectedValue(new Error('no'))
    const wrapper = await mountView({ redirect_uri: APP })
    await wrapper.get('[data-test="authorize"]').trigger('click')
    await flushPromises()
    expect(wrapper.get('[role="alert"]').text()).toContain('Could not authorize')
    expect(mocks.leaveSite).not.toHaveBeenCalled()
  })
})
