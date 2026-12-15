import { beforeEach, describe, expect, it, vi } from 'vitest'
import { defineComponent, h } from 'vue'
import { mount } from '@vue/test-utils'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import type { LeagueDetail, LifeSessionDetail } from '@/lib/api'

// The league and life-counter caches are coupled both ways (docs/invariants.md "Tools:
// leagues"): standings are derived from life games, so a life write that changes a result or a
// game's existence must mark the league family stale, and a league write that creates or unlinks
// a life game must mark the life queries stale. These pin both directions against a real
// QueryClient, with only the network functions stubbed.

vi.mock('@/stores/auth', () => ({
  useAuthStore: () => ({
    isAuthenticated: true,
    authFetch: <T>(fn: (token: string) => Promise<T>) => fn('token'),
  }),
}))

const api = vi.hoisted(() => ({
  finishLifeSession: vi.fn<(...args: unknown[]) => Promise<unknown>>(),
  deleteLifeSession: vi.fn<(...args: unknown[]) => Promise<unknown>>(),
  startLeagueMatch: vi.fn<(...args: unknown[]) => Promise<unknown>>(),
  deleteLeagueMatch: vi.fn<(...args: unknown[]) => Promise<unknown>>(),
  addLeaguePlayer: vi.fn<(...args: unknown[]) => Promise<unknown>>(),
}))

vi.mock('@/lib/api/life', async (importOriginal) => ({
  ...(await importOriginal<object>()),
  finishLifeSession: api.finishLifeSession,
  deleteLifeSession: api.deleteLifeSession,
}))
vi.mock('@/lib/api/leagues', async (importOriginal) => ({
  ...(await importOriginal<object>()),
  startLeagueMatch: api.startLeagueMatch,
  deleteLeagueMatch: api.deleteLeagueMatch,
  addLeaguePlayer: api.addLeaguePlayer,
}))

const { useDeleteLifeSessionMutation, useFinishLifeSessionMutation } =
  await import('@/composables/useLifeCounter')
const {
  leagueDetailKey,
  leagueListKey,
  useAddLeaguePlayerMutation,
  useDeleteLeagueMatchMutation,
  useStartLeagueMatchMutation,
} = await import('@/composables/useLeagues')

function leagueDetail(id = 7): LeagueDetail {
  return {
    league: {
      id,
      game: 'mtg',
      name: 'Thursday',
      format: null,
      pod_size: 4,
      starting_life: 40,
      win_points: 3,
      draw_points: 1,
      loss_points: 0,
      status: 'active',
      player_count: 0,
      round_count: 0,
      match_count: 0,
      finished_match_count: 0,
      created_at: '',
      updated_at: '',
    },
    players: [],
    standings: [],
    rounds: [],
    decks: [],
  }
}

function lifeDetail(id: number, league: LifeSessionDetail['league'] = null): LifeSessionDetail {
  return {
    session: { id } as LifeSessionDetail['session'],
    events: [],
    counters: [],
    league,
  }
}

/** Run composables inside a mounted component wired to `qc`. */
function withQueryClient<T>(qc: QueryClient, setup: () => T): T {
  let result!: T
  mount(
    defineComponent({
      setup() {
        result = setup()
        return () => h('div')
      },
    }),
    { global: { plugins: [[VueQueryPlugin, { queryClient: qc }]] } },
  )
  return result
}

/** Seed a cache entry and report whether it has since been invalidated. */
function seed(qc: QueryClient, key: readonly unknown[]) {
  qc.setQueryData(key, { seeded: true })
  return () => qc.getQueryState(key)?.isInvalidated ?? false
}

let qc: QueryClient
beforeEach(() => {
  qc = new QueryClient()
  for (const fn of Object.values(api)) fn.mockReset()
})

describe('life writes refresh the leagues', () => {
  it('finishing a league game marks the league family stale', async () => {
    const list = seed(qc, leagueListKey('mtg'))
    const detail = seed(qc, leagueDetailKey('mtg', 7))
    api.finishLifeSession.mockResolvedValue(
      lifeDetail(5, { league_id: 7, league_name: 'T', match_id: 1, round: 1, table_number: 1 }),
    )
    const finish = withQueryClient(qc, () => useFinishLifeSessionMutation())
    await finish.mutateAsync({ game: 'mtg', sessionId: 5, winnerPlayerId: 1 })
    expect(list()).toBe(true)
    expect(detail()).toBe(true)
  })

  it('finishing a game in no league leaves the leagues alone', async () => {
    const detail = seed(qc, leagueDetailKey('mtg', 7))
    api.finishLifeSession.mockResolvedValue(lifeDetail(5))
    const finish = withQueryClient(qc, () => useFinishLifeSessionMutation())
    await finish.mutateAsync({ game: 'mtg', sessionId: 5, winnerPlayerId: null })
    expect(detail()).toBe(false)
  })

  it('deleting a game marks the league family stale (its match returns to pending)', async () => {
    const detail = seed(qc, leagueDetailKey('mtg', 7))
    const otherGame = seed(qc, leagueDetailKey('pkm', 7))
    api.deleteLifeSession.mockResolvedValue(undefined)
    const remove = withQueryClient(qc, () => useDeleteLifeSessionMutation())
    await remove.mutateAsync({ game: 'mtg', sessionId: 5 })
    expect(detail()).toBe(true)
    expect(otherGame()).toBe(false)
  })
})

describe('league writes', () => {
  it('adopt the echoed detail and refresh the list without touching the life queries', async () => {
    const list = seed(qc, leagueListKey('mtg'))
    const life = seed(qc, ['life-session', 'mtg', 5])
    const echoed = leagueDetail()
    api.addLeaguePlayer.mockResolvedValue(echoed)
    const add = withQueryClient(qc, () => useAddLeaguePlayerMutation())
    await add.mutateAsync({ game: 'mtg', leagueId: 7, body: { name: 'Ada' } })
    expect(qc.getQueryData(leagueDetailKey('mtg', 7))).toBe(echoed)
    expect(list()).toBe(true)
    expect(life()).toBe(false)
  })

  it('starting a match adopts both the league and the new life game', async () => {
    const sessions = seed(qc, ['life-sessions', 'mtg'])
    const started = { session: lifeDetail(9), league: leagueDetail() }
    api.startLeagueMatch.mockResolvedValue(started)
    const start = withQueryClient(qc, () => useStartLeagueMatchMutation())
    await start.mutateAsync({ game: 'mtg', leagueId: 7, matchId: 3 })
    expect(qc.getQueryData(leagueDetailKey('mtg', 7))).toBe(started.league)
    expect(qc.getQueryData(['life-session', 'mtg', 9])).toBe(started.session)
    expect(sessions()).toBe(true)
  })

  it('deleting a match refreshes the life game it unlinked', async () => {
    const life = seed(qc, ['life-session', 'mtg', 5])
    api.deleteLeagueMatch.mockResolvedValue(leagueDetail())
    const remove = withQueryClient(qc, () => useDeleteLeagueMatchMutation())
    await remove.mutateAsync({ game: 'mtg', leagueId: 7, matchId: 3 })
    expect(life()).toBe(true)
  })
})
