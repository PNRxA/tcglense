import { beforeEach, describe, expect, it, vi } from 'vitest'
import { flushPromises, mount } from '@vue/test-utils'
import { createMemoryHistory, createRouter } from 'vue-router'
import LeaguesView from '@/views/LeaguesView.vue'
import type { League } from '@/lib/api'

// The leagues landing: running leagues ahead of finished ones, an empty state that says what a
// league is for, and creating one lands on its page.

const state = vi.hoisted(() => ({ leagues: [] as League[] }))
const create = vi.hoisted(() => vi.fn<(vars: unknown) => Promise<unknown>>())

vi.mock('@/composables/useCatalog', async () => {
  const { ref } = await import('vue')
  return { useGameName: () => ref('Magic: The Gathering') }
})
vi.mock('@/composables/useLeagues', async () => {
  const { ref } = await import('vue')
  return {
    useLeaguesQuery: () => ({
      data: ref({ data: state.leagues }),
      isPending: ref(false),
      isLoadingError: ref(false),
      isRefetchError: ref(false),
    }),
    useCreateLeagueMutation: () => ({ mutateAsync: create, isPending: ref(false) }),
  }
})

function league(over: Partial<League> = {}): League {
  return {
    id: 1,
    game: 'mtg',
    name: 'Thursday league',
    format: 'Commander',
    pod_size: 4,
    starting_life: 40,
    win_points: 3,
    draw_points: 1,
    loss_points: 0,
    status: 'active',
    player_count: 5,
    round_count: 2,
    match_count: 3,
    finished_match_count: 1,
    created_at: '2026-12-01T00:00:00Z',
    updated_at: '2026-12-01T00:00:00Z',
    ...over,
  }
}

async function mountView() {
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [
      { path: '/', component: { template: '<div />' } },
      { path: '/tools', component: { template: '<div />' } },
      { path: '/tools/:game', component: { template: '<div />' } },
      { path: '/tools/:game/life', component: { template: '<div />' } },
      { path: '/tools/:game/leagues', component: { template: '<div />' } },
      { path: '/tools/:game/leagues/:leagueId', component: { template: '<div />' } },
    ],
  })
  await router.push('/tools/mtg/leagues')
  await router.isReady()
  const wrapper = mount(LeaguesView, {
    props: { game: 'mtg' },
    global: { plugins: [router] },
    attachTo: document.body,
  })
  await flushPromises()
  return { wrapper, router }
}

beforeEach(() => {
  state.leagues = []
  create.mockReset()
  document.body.innerHTML = ''
})

describe('LeaguesView', () => {
  it('explains leagues when there are none', async () => {
    const { wrapper } = await mountView()
    expect(wrapper.text()).toContain('No leagues yet')
  })

  it('lists running leagues before finished ones, with their counts', async () => {
    state.leagues = [
      league({ id: 2, name: 'Old league', status: 'finished' }),
      league({ id: 1, name: 'Thursday league' }),
    ]
    const { wrapper } = await mountView()
    const headings = wrapper.findAll('h2').map((h) => h.text())
    expect(headings).toEqual(['Running', 'Finished'])
    const links = wrapper.findAll('a[href^="/tools/mtg/leagues/"]')
    expect(links.map((a) => a.attributes('href'))).toEqual([
      '/tools/mtg/leagues/1',
      '/tools/mtg/leagues/2',
    ])
    expect(links[0]!.text()).toContain('5 players · 2 rounds · 1 game played')
  })

  it('creates a league from the dialog and opens it', async () => {
    create.mockResolvedValue({ league: league({ id: 12 }) })
    const { wrapper, router } = await mountView()
    const trigger = wrapper.findAll('button').find((b) => b.text().includes('New league'))!
    await trigger.trigger('click')
    await flushPromises()

    const name = document.getElementById('new-league-name') as HTMLInputElement
    name.value = 'Friday pod'
    name.dispatchEvent(new Event('input'))
    const roster = document.getElementById('new-league-players') as HTMLTextAreaElement
    roster.value = 'Ada\nBo\nada\nCy'
    roster.dispatchEvent(new Event('input'))
    await flushPromises()
    name.closest('form')!.dispatchEvent(new Event('submit'))
    await flushPromises()

    expect(create).toHaveBeenCalledWith({
      game: 'mtg',
      body: expect.objectContaining({
        name: 'Friday pod',
        pod_size: 4,
        starting_life: 40,
        players: ['Ada', 'Bo', 'Cy'],
      }),
    })
    expect(router.currentRoute.value.fullPath).toBe('/tools/mtg/leagues/12')
  })
})
