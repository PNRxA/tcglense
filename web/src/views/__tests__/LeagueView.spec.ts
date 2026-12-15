import { beforeEach, describe, expect, it, vi } from 'vitest'
import { flushPromises, mount } from '@vue/test-utils'
import { createMemoryHistory, createRouter } from 'vue-router'
import LeagueView from '@/views/LeagueView.vue'
import { ApiError, type LeagueDetail, type LeagueMatch } from '@/lib/api'

// The league page is one engine (`useLeagueDetail`) over the league composables, so these tests
// mount the real view + engine with only the network layer stubbed: what the user sees for a
// league in each state, and that each control reaches the right write.

const state = vi.hoisted(() => ({
  detail: null as LeagueDetail | null,
}))

const writes = vi.hoisted(() => {
  const make = () => vi.fn<(vars: unknown) => Promise<unknown>>()
  return {
    update: make(),
    remove: make(),
    addPlayer: make(),
    updatePlayer: make(),
    removePlayer: make(),
    pair: make(),
    createMatch: make(),
    attach: make(),
    deleteMatch: make(),
    start: make(),
  }
})

vi.mock('@/composables/useCatalog', async () => {
  const { ref } = await import('vue')
  return { useGameName: () => ref('Magic: The Gathering') }
})
vi.mock('@/composables/useLifeCounter', async () => {
  const { ref } = await import('vue')
  return {
    useLifeSessionsQuery: () => ({
      data: ref({ data: [] }),
      isPending: ref(false),
      isError: ref(false),
    }),
  }
})
vi.mock('@/composables/useLeagues', async () => {
  const { ref } = await import('vue')
  const hook = (fn: (vars: unknown) => Promise<unknown>) => () => ({
    mutateAsync: fn,
    isPending: ref(false),
  })
  return {
    useLeagueQuery: () => ({
      data: ref(state.detail),
      isPending: ref(false),
      isError: ref(false),
      error: ref(null),
    }),
    useUpdateLeagueMutation: hook(writes.update),
    useDeleteLeagueMutation: hook(writes.remove),
    useAddLeaguePlayerMutation: hook(writes.addPlayer),
    useUpdateLeaguePlayerMutation: hook(writes.updatePlayer),
    useRemoveLeaguePlayerMutation: hook(writes.removePlayer),
    usePairLeagueRoundMutation: hook(writes.pair),
    useCreateLeagueMatchMutation: hook(writes.createMatch),
    useAttachLeagueMatchMutation: hook(writes.attach),
    useDeleteLeagueMatchMutation: hook(writes.deleteMatch),
    useStartLeagueMatchMutation: hook(writes.start),
  }
})

function match(over: Partial<LeagueMatch> = {}): LeagueMatch {
  return {
    id: 10,
    round: 1,
    table_number: 1,
    state: 'pending',
    session_id: null,
    players: [
      { league_player_id: 1, name: 'Ada', result: null, life: null },
      { league_player_id: 2, name: 'Bo', result: null, life: null },
    ],
    ...over,
  }
}

function makeDetail(over: Partial<LeagueDetail> = {}): LeagueDetail {
  const players = ['Ada', 'Bo', 'Cy'].map((name, index) => ({
    id: index + 1,
    position: index,
    name,
    deck_id: null,
    deck_name: null,
    commander_card_id: null,
    commander_name: null,
    dropped: false,
  }))
  return {
    league: {
      id: 7,
      game: 'mtg',
      name: 'Thursday league',
      format: 'Commander',
      pod_size: 4,
      starting_life: 40,
      win_points: 3,
      draw_points: 1,
      loss_points: 0,
      status: 'active',
      player_count: 3,
      round_count: 0,
      match_count: 0,
      finished_match_count: 0,
      created_at: '2026-12-01T00:00:00Z',
      updated_at: '2026-12-01T00:00:00Z',
    },
    players,
    standings: players.map((player, index) => ({
      league_player_id: player.id,
      name: player.name,
      rank: index + 1,
      played: index === 0 ? 1 : 0,
      wins: index === 0 ? 1 : 0,
      losses: 0,
      draws: 0,
      byes: 0,
      points: index === 0 ? 3 : 0,
      win_rate: index === 0 ? 1 : null,
      dropped: false,
    })),
    rounds: [],
    decks: [],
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
      { path: '/tools/:game/leagues', component: { template: '<div />' } },
      { path: '/tools/:game/leagues/:leagueId', component: { template: '<div />' } },
      { path: '/tools/:game/life/:sessionId', component: { template: '<div />' } },
      { path: '/decks/:game/:id', component: { template: '<div />' } },
      { path: '/cards/:game/cards/:id', component: { template: '<div />' } },
    ],
  })
  await router.push('/tools/mtg/leagues/7')
  await router.isReady()
  const wrapper = mount(LeagueView, {
    props: { game: 'mtg', leagueId: '7' },
    global: { plugins: [router] },
    attachTo: document.body,
  })
  await flushPromises()
  return { wrapper, router }
}

function buttonByText(wrapper: Awaited<ReturnType<typeof mountView>>['wrapper'], text: string) {
  return wrapper.findAll('button').find((button) => button.text().includes(text))
}

beforeEach(() => {
  state.detail = makeDetail()
  for (const write of Object.values(writes)) write.mockReset()
  document.body.innerHTML = ''
})

describe('LeagueView', () => {
  it('shows the standings, with no games as a dash rather than 0%', async () => {
    const { wrapper } = await mountView()
    const rows = wrapper.findAll('tbody tr')
    expect(rows).toHaveLength(3)
    expect(rows[0]!.text()).toContain('Ada')
    expect(rows[0]!.text()).toContain('100%')
    expect(rows[1]!.text()).toContain('—')
    expect(rows[1]!.text()).not.toContain('0%')
  })

  it('prompts for the first round on a fresh league and pairs it', async () => {
    writes.pair.mockResolvedValue(makeDetail())
    const { wrapper } = await mountView()
    expect(wrapper.text()).toContain('No rounds yet')

    const pair = buttonByText(wrapper, 'Pair round 1')!
    expect(pair.attributes('disabled')).toBeUndefined()
    pair.element.closest('form')!.dispatchEvent(new Event('submit'))
    await flushPromises()
    expect(writes.pair).toHaveBeenCalledWith(
      expect.objectContaining({ game: 'mtg', leagueId: 7, body: { method: 'swiss' } }),
    )
  })

  it('prompts for players on an empty roster', async () => {
    state.detail = makeDetail({ players: [], standings: [] })
    const { wrapper } = await mountView()
    expect(wrapper.text()).toContain('No players yet')
    expect(buttonByText(wrapper, 'Pair round 1')!.attributes('disabled')).toBeDefined()
    expect(wrapper.text()).toContain('at least two active players')
  })

  it('disables pairing with the reason while a table is unfinished', async () => {
    state.detail = makeDetail({
      rounds: [{ round: 1, matches: [match({ state: 'active', session_id: 42 })] }],
    })
    const { wrapper } = await mountView()
    expect(buttonByText(wrapper, 'Pair round 2')!.attributes('disabled')).toBeDefined()
    expect(wrapper.text()).toContain('Round 1 still has 1 game to finish')
    // An active table links to its game rather than offering a second start.
    expect(wrapper.find('a[href="/tools/mtg/life/42"]').text()).toContain('Open game')
  })

  it('starts a pending table and goes to its life game', async () => {
    state.detail = makeDetail({ rounds: [{ round: 1, matches: [match()] }] })
    writes.start.mockResolvedValue({
      session: { session: { id: 99 }, events: [], counters: [] },
      league: makeDetail(),
    })
    const { wrapper, router } = await mountView()
    await buttonByText(wrapper, 'Start game')!.trigger('click')
    await flushPromises()
    expect(writes.start).toHaveBeenCalledWith({ game: 'mtg', leagueId: 7, matchId: 10 })
    expect(router.currentRoute.value.fullPath).toBe('/tools/mtg/life/99')
  })

  it('shows a refused start in the page alert', async () => {
    state.detail = makeDetail({ rounds: [{ round: 1, matches: [match()] }] })
    writes.start.mockRejectedValue(new ApiError('this match already has a game', 409))
    const { wrapper } = await mountView()
    await buttonByText(wrapper, 'Start game')!.trigger('click')
    await flushPromises()
    expect(wrapper.find('[role="alert"]').text()).toBe('This match already has a game.')
  })

  it('offers a drop when removing a member who has played is refused', async () => {
    writes.removePlayer.mockRejectedValue(
      new ApiError('this player is in a match; drop them instead', 409),
    )
    writes.updatePlayer.mockResolvedValue(makeDetail())
    const { wrapper } = await mountView()
    await wrapper.find('button[aria-label="Remove Bo"]').trigger('click')
    await flushPromises()
    expect(wrapper.text()).toContain('Bo has sat at a table')

    await buttonByText(wrapper, 'Drop Bo')!.trigger('click')
    await flushPromises()
    expect(writes.updatePlayer).toHaveBeenCalledWith({
      game: 'mtg',
      leagueId: 7,
      playerId: 2,
      body: { dropped: true },
    })
  })

  it('freezes write controls on a finished league but keeps reopen', async () => {
    const detail = makeDetail({ rounds: [{ round: 1, matches: [match()] }] })
    detail.league.status = 'finished'
    state.detail = detail
    writes.update.mockResolvedValue(makeDetail())
    const { wrapper } = await mountView()

    expect(wrapper.text()).toContain('This league is finished')
    expect(buttonByText(wrapper, 'Start game')!.attributes('disabled')).toBeDefined()
    expect(buttonByText(wrapper, 'Add table')!.attributes('disabled')).toBeDefined()
    expect(buttonByText(wrapper, 'Add a player')!.attributes('disabled')).toBeDefined()
    expect(wrapper.find('button[aria-label="Remove Ada"]').attributes('disabled')).toBeDefined()
    // No pairing control at all once finished.
    expect(buttonByText(wrapper, 'Pair round')).toBeUndefined()

    await buttonByText(wrapper, 'Reopen')!.trigger('click')
    await flushPromises()
    expect(writes.update).toHaveBeenCalledWith({
      game: 'mtg',
      leagueId: 7,
      body: { status: 'active' },
    })
  })

  it('highlights the winner of a finished table and links the deck records', async () => {
    state.detail = makeDetail({
      rounds: [
        {
          round: 1,
          matches: [
            match({
              state: 'finished',
              session_id: 5,
              players: [
                { league_player_id: 1, name: 'Ada', result: 'win', life: 7 },
                { league_player_id: 2, name: 'Bo', result: 'loss', life: 0 },
              ],
            }),
          ],
        },
      ],
      decks: [
        {
          league_player_id: 1,
          player_name: 'Ada',
          deck_id: 3,
          deck_name: 'Atraxa superfriends',
          commander_card_id: null,
          commander_name: null,
          played: 1,
          wins: 1,
          losses: 0,
          draws: 0,
          win_rate: 1,
        },
        {
          league_player_id: 2,
          player_name: 'Bo',
          deck_id: null,
          deck_name: null,
          commander_card_id: null,
          commander_name: null,
          played: 1,
          wins: 0,
          losses: 1,
          draws: 0,
          win_rate: 0,
        },
      ],
    })
    const { wrapper } = await mountView()
    const winner = wrapper.find('[aria-label="Winner"]')
    expect(winner.exists()).toBe(true)
    expect(winner.element.closest('li')?.textContent).toContain('Ada')
    expect(wrapper.find('a[href="/decks/mtg/3"]').text()).toContain('Atraxa superfriends')
    expect(wrapper.text()).toContain('Unknown deck')
    expect(wrapper.find('a[href="/tools/mtg/life/5"]').text()).toContain('View game')
  })
})
