import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { enableAutoUnmount, flushPromises, mount } from '@vue/test-utils'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { createPinia, setActivePinia } from 'pinia'
import { createMemoryHistory, createRouter } from 'vue-router'
import { useAuthStore } from '@/stores/auth'
import ScanView from '../ScanView.vue'

const mocks = vi.hoisted(() => ({
  getConfig: vi.fn<() => Promise<unknown>>(),
  // Setting the workspace up is what loads the scanner, so counting its setups is the test.
  workspaceSetup: vi.fn<() => void>(),
  workspaceGone: vi.fn<() => void>(),
}))
vi.mock('@/lib/api', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/api')>()),
  getConfig: mocks.getConfig,
}))
vi.mock('@/components/collection/ScanWorkspace.vue', async () => {
  const { defineComponent, h, onBeforeUnmount } = await import('vue')
  return {
    default: defineComponent(() => {
      mocks.workspaceSetup()
      onBeforeUnmount(mocks.workspaceGone)
      return () => h('div', { 'data-test': 'workspace' })
    }),
  }
})

enableAutoUnmount(afterEach)
const getUserMedia = vi.fn<() => Promise<MediaStream>>()

beforeEach(() => {
  vi.clearAllMocks()
  mocks.getConfig.mockResolvedValue({ mcp_enabled: true })
  vi.stubGlobal('navigator', { ...navigator, mediaDevices: { getUserMedia } })
})
afterEach(() => {
  vi.unstubAllGlobals()
})

async function mountScan(session: 'guest' | 'unresolved' | 'signed-in', path = '/scan') {
  const pinia = createPinia()
  setActivePinia(pinia)
  const auth = useAuthStore()
  auth.sessionResolved = session !== 'unresolved'
  if (session === 'signed-in') auth.accessToken = 'token'
  const authFetch = vi.spyOn(auth, 'authFetch')
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [{ path: '/:all(.*)*', component: { template: '<div />' } }],
  })
  await router.push(path)
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  const wrapper = mount(ScanView, {
    global: { plugins: [pinia, router, [VueQueryPlugin, { queryClient }]] },
  })
  await flushPromises()
  await flushPromises()
  return { wrapper, auth, authFetch }
}
const redirects = (wrapper: Awaited<ReturnType<typeof mountScan>>['wrapper']) =>
  wrapper.findAll('a').map((a) => {
    const [path, query] = (a.attributes('href') ?? '').split('?redirect=')
    return [path, decodeURIComponent(query ?? '')]
  })

describe('ScanView', () => {
  it('explains scanning to a signed-out visitor, without the scanner, the camera or an authed read', async () => {
    const { wrapper, authFetch } = await mountScan('guest', '/scan?to=binder:12:gaps')
    expect(wrapper.find('h1').text()).toBe('Sign in to scan cards')
    expect(wrapper.text()).toContain('Add cards by voice')
    expect(wrapper.find('[aria-label="Hide this tip"]').exists()).toBe(false)
    expect(redirects(wrapper)).toEqual([
      ['/login', '/scan?to=binder:12:gaps'],
      ['/register', '/scan?to=binder:12:gaps'],
      ['/register', '/integrations#connected-apps'],
    ])
    expect(mocks.workspaceSetup).not.toHaveBeenCalled()
    expect(getUserMedia).not.toHaveBeenCalled()
    expect(authFetch).not.toHaveBeenCalled()
  })

  it('leaves the assistant out where the deployment has no MCP, or the config fails', async () => {
    for (const answer of [
      () => mocks.getConfig.mockResolvedValue({ mcp_enabled: false }),
      () => mocks.getConfig.mockRejectedValue(new Error('down')),
    ]) {
      answer()
      const { wrapper } = await mountScan('guest')
      expect(wrapper.find('h1').text()).toBe('Sign in to scan cards')
      expect(wrapper.text()).not.toMatch(/MCP|assistant/)
    }
  })

  it('holds the signed-out page until the config says which layout it has', async () => {
    mocks.getConfig.mockReturnValue(new Promise(() => {}))
    const { wrapper } = await mountScan('guest')
    expect(wrapper.find('[role="status"]').exists()).toBe(true)
    expect(wrapper.find('h1').exists()).toBe(false)
  })

  it('never shows a returning user the prompt while their session is restored', async () => {
    const { wrapper, auth } = await mountScan('unresolved')
    expect(wrapper.find('[role="status"]').exists()).toBe(true)
    expect(wrapper.findAll('a')).toHaveLength(0)
    expect(mocks.workspaceSetup).not.toHaveBeenCalled()

    auth.accessToken = 'token'
    await flushPromises()
    expect(wrapper.find('[data-test="workspace"]').exists()).toBe(true)
  })

  it('keeps the scan on screen when the session expires in the middle of it', async () => {
    const { wrapper, auth } = await mountScan('signed-in')
    auth.accessToken = null
    await flushPromises()
    expect(auth.isAuthenticated).toBe(false)
    expect(wrapper.find('[data-test="workspace"]').exists()).toBe(true)
    expect(mocks.workspaceGone).not.toHaveBeenCalled()
    expect(mocks.workspaceSetup).toHaveBeenCalledOnce()
  })
})
