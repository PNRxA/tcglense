import { beforeEach, describe, expect, it, vi } from 'vitest'
import { ApiError, type LoadPlayDeckBody } from '@/lib/api'
import { useDraftPlayRoom } from '../useDraftPlayRoom'

// "Play against the bots": one room per panel (a retry reuses it, never piling up lobbies),
// the saved deck when it can sit down, and the draft's own auto-build when it can't.

const state = vi.hoisted(() => ({
  created: 0,
  loads: [] as unknown[],
  load: null as unknown as (vars: { code: string; body: unknown }) => Promise<unknown>,
  push: vi.fn<(to: unknown) => Promise<undefined>>(async () => undefined),
}))

vi.mock('vue-router', () => ({ useRouter: () => ({ push: state.push }) }))
vi.mock('@/lib/playSeat', () => ({ rememberSeatToken: vi.fn<() => void>() }))
vi.mock('@/composables/usePlayRooms', async () => {
  const { ref } = await import('vue')
  return {
    useCreatePlayRoom: () => ({
      isPending: ref(false),
      mutateAsync: async () => {
        state.created += 1
        return {
          room: { code: `ROOM${state.created}` },
          seat: { id: state.created },
          seat_token: `token-${state.created}`,
        }
      },
    }),
    useLoadPlaySeatDeck: () => ({
      isPending: ref(false),
      mutateAsync: async (vars: { code: string; body: unknown }) => {
        state.loads.push({ code: vars.code, body: vars.body })
        return state.load(vars)
      },
    }),
  }
})

const opts = (deckId: number | null) => ({
  game: 'mtg',
  draftId: 9,
  deckId,
  productName: 'Dummy Play Booster',
  botSeat: 2,
})

const drafted: LoadPlayDeckBody = { source: 'draft', session_id: 9, seat: 0 }

describe('useDraftPlayRoom', () => {
  beforeEach(() => {
    state.created = 0
    state.loads = []
    state.push.mockClear()
    state.load = async () => ({})
  })

  it('sits the saved deck down and walks into the lobby', async () => {
    const room = useDraftPlayRoom()
    await room.open(opts(42))
    expect(state.loads).toEqual([{ code: 'ROOM1', body: { source: 'deck', deck_id: 42 } }])
    expect(state.push).toHaveBeenCalledWith({
      path: '/tools/mtg/play/ROOM1',
      query: { draft: '9', bot: '2' },
    })
    expect(room.error.value).toBeNull()
  })

  it('plays the auto-build when nothing was saved', async () => {
    await useDraftPlayRoom().open(opts(null))
    expect(state.loads).toEqual([{ code: 'ROOM1', body: drafted }])
  })

  it('falls back to the auto-build for a pool-only or deleted saved deck', async () => {
    for (const refusal of [
      new ApiError('that deck has no cards to play with', 422),
      new ApiError('deck not found', 404),
    ]) {
      state.loads = []
      state.load = async (vars) => {
        if ((vars.body as LoadPlayDeckBody).source === 'deck') throw refusal
        return {}
      }
      await useDraftPlayRoom().open(opts(42))
      expect(state.loads.map((l) => (l as { body: LoadPlayDeckBody }).body.source)).toEqual([
        'deck',
        'draft',
      ])
    }
  })

  it('reuses its room on a retry instead of opening another', async () => {
    state.load = async () => {
      throw new ApiError('this table has already started', 409)
    }
    const room = useDraftPlayRoom()
    await room.open(opts(42))
    expect(room.error.value).toMatch(/The room is open, but the deck didn't load/)
    expect(room.openedRoom.value?.path).toBe('/tools/mtg/play/ROOM1')
    await room.open(opts(42))
    expect(state.created).toBe(1)
    expect(state.loads.every((l) => (l as { code: string }).code === 'ROOM1')).toBe(true)
    expect(state.push).not.toHaveBeenCalled()
  })

  it('forgets a room that has gone, so the next click opens a fresh one', async () => {
    state.load = async () => {
      throw new ApiError('room not found', 404)
    }
    const room = useDraftPlayRoom()
    await room.open(opts(42))
    expect(room.error.value).toMatch(/closed/)
    state.load = async () => ({})
    await room.open(opts(42))
    expect(state.created).toBe(2)
    expect(state.push).toHaveBeenCalledWith(
      expect.objectContaining({ path: '/tools/mtg/play/ROOM2' }),
    )
  })
})
