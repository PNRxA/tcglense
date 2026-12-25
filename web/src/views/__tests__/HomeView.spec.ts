import { beforeEach, describe, expect, it, vi } from 'vitest'
import { mount } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'
import { nextTick, toValue } from 'vue'
import { homePageMeta, pageMetaOptions } from '@/lib/pageMeta'
import { useAuthStore } from '@/stores/auth'
import HomeView from '../HomeView.vue'

const seo = vi.hoisted(() => ({ usePageMeta: vi.fn<(options: unknown) => void>() }))
vi.mock('@/lib/seo', () => seo)
vi.mock('@/components/home/HomeDashboard.vue', () => ({
  default: { template: '<div data-test="dashboard" />' },
}))
vi.mock('@/components/home/HomeLanding.vue', () => ({
  default: { template: '<div data-test="landing" />' },
}))

const HINT = 'tcglense_home_signed_in'

function mountHome(setup: (auth: ReturnType<typeof useAuthStore>) => void = () => {}) {
  const pinia = createPinia()
  setActivePinia(pinia)
  const auth = useAuthStore()
  setup(auth)
  const wrapper = mount(HomeView, { global: { plugins: [pinia] } })
  const shows = () => wrapper.get('[data-test]').attributes('data-test')
  return { wrapper, auth, shows }
}

beforeEach(() => {
  localStorage.clear()
  seo.usePageMeta.mockClear()
})

describe('HomeView', () => {
  it('shows the dashboard to a signed-in user and the landing to a guest', () => {
    expect(mountHome((auth) => (auth.accessToken = 'token')).shows()).toBe('dashboard')
    localStorage.clear()
    expect(mountHome((auth) => (auth.sessionResolved = true)).shows()).toBe('landing')
  })

  it('gives a first-time visitor the landing without waiting for the session', () => {
    expect(mountHome().shows()).toBe('landing')
  })

  it('never shows a returning signed-in user the landing while the session restores', async () => {
    mountHome((auth) => {
      auth.accessToken = 'token'
      auth.sessionResolved = true
    }).wrapper.unmount()
    await nextTick()
    expect(localStorage.getItem(HINT)).toBe('1')

    const { auth, shows } = mountHome()
    expect(shows()).toBe('dashboard')
    auth.accessToken = 'token'
    auth.sessionResolved = true
    await nextTick()
    expect(shows()).toBe('dashboard')
  })

  it('falls back to the landing, and forgets, once the session turns out to be gone', async () => {
    localStorage.setItem(HINT, '1')
    const { auth, shows } = mountHome()
    auth.sessionResolved = true
    await nextTick()
    await nextTick()
    expect(shows()).toBe('landing')
    expect(localStorage.getItem(HINT)).toBe('0')
  })

  it('keeps the memory through a restore that failed without an answer', async () => {
    localStorage.setItem(HINT, '1')
    const { auth } = mountHome()
    auth.restoreRecoverable = true
    auth.sessionResolved = true
    await nextTick()
    await nextTick()
    expect(localStorage.getItem(HINT)).toBe('1')
  })

  it('keeps the head the server renders for `/`, whoever is looking', () => {
    mountHome((auth) => (auth.accessToken = 'token'))
    const passed = seo.usePageMeta.mock.calls[0]?.[0] as ReturnType<typeof pageMetaOptions>
    const expected = pageMetaOptions(homePageMeta)
    for (const key of Object.keys(expected) as (keyof typeof expected)[]) {
      expect(toValue(passed[key] as () => unknown)).toEqual(toValue(expected[key] as () => unknown))
    }
  })
})
