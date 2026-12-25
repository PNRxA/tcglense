import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { createMemoryHistory, createRouter } from 'vue-router'
import { ApiError, type LifeSessionDetail } from '@/lib/api'
import { useAuthStore } from '@/stores/auth'
import { useShellStore } from '@/stores/shell'

// The site's chrome is hidden only while the full-screen mat is what's on screen: a running game
// survives a failed background read, and the pages that replace the mat get the chrome back.

const api = vi.hoisted(() => ({ getLifeSession: vi.fn<() => Promise<LifeSessionDetail>>() }))
vi.mock('@/lib/api/life', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/api/life')>()),
  getLifeSession: api.getLifeSession,
}))
vi.mock('@/composables/useCatalog', async (importOriginal) => {
  const { computed } = await import('vue')
  return {
    ...(await importOriginal<typeof import('@/composables/useCatalog')>()),
    useGameName: () => computed(() => 'Magic: The Gathering'),
  }
})
vi.mock('@/composables/usePublicConfig', async (importOriginal) => {
  const { computed } = await import('vue')
  return {
    ...(await importOriginal<typeof import('@/composables/usePublicConfig')>()),
    useLifeDevicesEnabled: () => computed(() => false),
  }
})

const { default: LifeSessionView } = await import('../LifeSessionView.vue')

const GAME = {
  session: {
    id: 7,
    name: 'Friday pod',
    format: 'commander',
    status: 'active',
    layout: '',
    counters: [],
    started_at: '2026-12-01T00:00:00Z',
    finished_at: null,
    players: [],
  },
  events: [],
  counters: [],
} as unknown as LifeSessionDetail

let wrapper: VueWrapper
let queryClient: QueryClient

beforeEach(async () => {
  // A phone, so the running game opens in focus mode.
  vi.stubGlobal('matchMedia', () => ({
    matches: true,
    addEventListener() {},
    removeEventListener() {},
  }))
  const pinia = createPinia()
  setActivePinia(pinia)
  const auth = useAuthStore()
  auth.accessToken = 'token'
  auth.sessionResolved = true
  api.getLifeSession.mockReset().mockResolvedValue(GAME)
  queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [{ path: '/:rest(.*)*', component: { template: '<div />' } }],
  })
  wrapper = mount(LifeSessionView, {
    shallow: true,
    props: { game: 'mtg', sessionId: '7' },
    global: { plugins: [pinia, router, [VueQueryPlugin, { queryClient }]] },
  })
  await flushPromises()
})

afterEach(() => {
  wrapper.unmount()
  vi.unstubAllGlobals()
})

async function refetchFailing(status: number) {
  api.getLifeSession.mockRejectedValue(new ApiError('nope', status))
  await queryClient.refetchQueries({ queryKey: ['life-session'] })
  await flushPromises()
}

const mat = () => wrapper.find('life-mat-stub')

describe('LifeSessionView full screen', () => {
  it('keeps a running game on the table when a background read fails', async () => {
    expect(mat().exists()).toBe(true)
    expect(useShellStore().fullViewport).toBe(true)

    await refetchFailing(500)

    expect(mat().exists()).toBe(true)
    expect(wrapper.text()).not.toContain("Couldn't load the game.")
    expect(useShellStore().fullViewport).toBe(true)
  })

  it('gives the site chrome back when the game turns out to be deleted', async () => {
    await refetchFailing(404)

    expect(mat().exists()).toBe(false)
    expect(wrapper.text()).toContain("That game doesn't exist.")
    expect(useShellStore().fullViewport).toBe(false)
  })

  it('gives the site chrome back when the session ends mid-game', async () => {
    const auth = useAuthStore()
    auth.accessToken = null
    auth.user = null
    await flushPromises()

    expect(wrapper.find('life-sign-in-prompt-stub').exists()).toBe(true)
    expect(useShellStore().fullViewport).toBe(false)
  })
})
