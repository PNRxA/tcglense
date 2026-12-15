import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils'
import LeagueAttachDialog from '../LeagueAttachDialog.vue'
import type { LeagueDetail, LifeSession } from '@/lib/api'
import { LIFE_SESSIONS_MAX_LIMIT } from '@/lib/api/life'

// The attach dialog lists the newest life games, one server page at most. When that page comes
// back full there may be older games past it, so the copy must not claim it showed them all.

const state = vi.hoisted(() => ({
  sessions: [] as LifeSession[],
  limit: undefined as number | undefined,
}))

vi.mock('@/composables/useLifeCounter', async () => {
  const { ref } = await import('vue')
  return {
    useLifeSessionsQuery: (_game: unknown, _status: unknown, _enabled: unknown, limit?: number) => {
      state.limit = limit
      return {
        data: ref({ data: state.sessions }),
        isPending: ref(false),
        isError: ref(false),
      }
    },
  }
})

function session(id: number, names: string[] = ['Ada', 'Bo']): LifeSession {
  return {
    id,
    game: 'mtg',
    name: `Game ${id}`,
    format: null,
    starting_life: 40,
    layout: 'facing',
    counters: [],
    status: 'finished',
    players: names.map((name, position) => ({ id: id * 100 + position, name, position })),
    started_at: '2026-12-01T00:00:00Z',
    finished_at: null,
    created_at: '2026-12-01T00:00:00Z',
    updated_at: '2026-12-01T00:00:00Z',
  } as unknown as LifeSession
}

function detail(attached: number[] = []): LeagueDetail {
  return {
    league: {
      id: 7,
      game: 'mtg',
      name: 'Thursday league',
      format: null,
      pod_size: 2,
      starting_life: 40,
      win_points: 3,
      draw_points: 1,
      loss_points: 0,
      status: 'active',
      player_count: 0,
      round_count: attached.length ? 1 : 0,
      match_count: attached.length,
      finished_match_count: 0,
      created_at: '2026-12-01T00:00:00Z',
      updated_at: '2026-12-01T00:00:00Z',
    },
    players: [],
    standings: [],
    rounds: attached.length
      ? [
          {
            round: 1,
            matches: attached.map((sessionId, index) => ({
              id: index + 1,
              round: 1,
              table_number: index + 1,
              state: 'finished',
              session_id: sessionId,
              players: [],
            })),
          },
        ]
      : [],
    decks: [],
  }
}

let wrapper: VueWrapper

async function mountDialog(attached: number[] = []) {
  wrapper = mount(LeagueAttachDialog, {
    props: { detail: detail(attached), game: 'mtg', open: true },
    attachTo: document.body,
  })
  await flushPromises()
}

function dialogText(): string {
  return document.body.querySelector('[role="dialog"]')?.textContent ?? ''
}

beforeEach(() => {
  state.sessions = []
  state.limit = undefined
})

afterEach(() => {
  wrapper?.unmount()
  document.body.innerHTML = ''
})

describe('LeagueAttachDialog', () => {
  it('asks for the largest page of games', async () => {
    await mountDialog()
    expect(state.limit).toBe(LIFE_SESSIONS_MAX_LIMIT)
    expect(LIFE_SESSIONS_MAX_LIMIT).toBe(200)
  })

  it('claims every game is attached only when the page was not full', async () => {
    state.sessions = [session(1), session(2)]
    await mountDialog([1, 2])
    expect(dialogText()).toContain('every game of two or more players')
    expect(dialogText()).not.toContain('most recent')
  })

  it('says only the most recent games were checked when a full page is all attached', async () => {
    const ids = Array.from({ length: LIFE_SESSIONS_MAX_LIMIT }, (_, index) => index + 1)
    state.sessions = ids.map((id) => session(id))
    await mountDialog(ids)
    expect(dialogText()).toContain(`among your ${LIFE_SESSIONS_MAX_LIMIT} most recent`)
    expect(dialogText()).not.toContain('every game of two or more players')
  })

  it('notes that only the most recent games are listed when the page is full', async () => {
    const ids = Array.from({ length: LIFE_SESSIONS_MAX_LIMIT }, (_, index) => index + 1)
    state.sessions = ids.map((id) => session(id))
    await mountDialog([1])
    expect(
      document.body.querySelector('[data-testid="league-attach-truncated"]')?.textContent,
    ).toContain(`Only your ${LIFE_SESSIONS_MAX_LIMIT} most recent games are shown.`)
  })

  it('shows no truncation note for a short page', async () => {
    state.sessions = [session(1), session(2)]
    await mountDialog()
    expect(document.body.querySelector('[data-testid="league-attach-truncated"]')).toBeNull()
  })
})
