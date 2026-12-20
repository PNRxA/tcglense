import { beforeEach, describe, expect, it, vi } from 'vitest'
import { computed, ref } from 'vue'
import { useBinderGapReserve } from '@/composables/useBinderGapReserve'
import { ApiError, type BinderDetail, type BinderSlot } from '@/lib/api'
import { makeCard } from '@/test/fixtures'

// Leaving a gap by hand. Pinned: the first free slot skips filled and reserved pockets; every
// reserve sends the target position explicitly (never a finish, never a collection flag), then
// steps to the next free slot after the one reserved; a gap aimed at directly is re-reserved;
// an error is just an error and the target stays put.

const mocks = vi.hoisted(() => ({ reserve: vi.fn<(vars: unknown) => Promise<unknown>>() }))

vi.mock('@/composables/binderQueries', async () => {
  const { ref } = await import('vue')
  return {
    useReserveBinderSlotsMutation: () => ({ mutateAsync: mocks.reserve, isPending: ref(false) }),
  }
})

const sol = makeCard('sol', { name: 'Sol Ring' })
const drake = makeCard('drake', { name: 'Blue Drake' })

function slot(position: number): BinderSlot {
  return { position, foil: false, card: sol, price_usd: null, missing_from_collection: false }
}

function detail(over: Partial<BinderDetail> = {}): BinderDetail {
  return {
    id: 4,
    game: 'mtg',
    name: 'Wants',
    description: null,
    color: '#64748b',
    rows: 3,
    cols: 3,
    cover_slots: 0,
    linked: true,
    is_public: false,
    handle: null,
    summary: {
      card_count: 0,
      value_usd: null,
      unpriced_count: 0,
      missing_count: 0,
      reserved_count: 0,
      reserved_value_usd: null,
      reserved_unpriced_count: 0,
      fillable_count: 0,
    },
    slots: [],
    reserved: [],
    created_at: '2024-01-01T00:00:00Z',
    updated_at: '2024-01-01T00:00:00Z',
    ...over,
  }
}

function setup(binder: BinderDetail) {
  const b = ref(binder)
  return useBinderGapReserve(
    computed(() => 'mtg'),
    computed(() => b.value),
  )
}

beforeEach(() => {
  mocks.reserve.mockReset()
})

describe('useBinderGapReserve', () => {
  it('aims at the first slot neither filled nor reserved, or at the pocket given', () => {
    const gaps = setup(
      detail({ slots: [slot(0)], reserved: [{ position: 1, card: drake, fill_copy: null }] }),
    )
    gaps.aim()
    expect(gaps.target.value).toBe(2)
    gaps.aim(1)
    expect(gaps.target.value).toBe(1)
  })

  it('reserves the target explicitly, then steps to the next free slot', async () => {
    const gaps = setup(detail({ slots: [slot(0)] }))
    gaps.aim()
    mocks.reserve.mockResolvedValue({
      positions: [1],
      binder: detail({
        slots: [slot(0), slot(3)],
        reserved: [{ position: 1, card: sol, fill_copy: null }],
      }),
    })
    expect(await gaps.reserve(sol)).toBe(true)
    expect(mocks.reserve).toHaveBeenCalledWith({
      game: 'mtg',
      binderId: 4,
      items: [{ card_id: 'sol', position: 1 }],
    })
    expect(gaps.notice.value).toBe('Reserved slot 2 for Sol Ring.')
    expect(gaps.target.value).toBe(2)
  })

  it('re-reserves a gap it is aimed at', async () => {
    const gaps = setup(detail({ reserved: [{ position: 5, card: drake, fill_copy: null }] }))
    gaps.aim(5)
    mocks.reserve.mockResolvedValue({
      positions: [5],
      binder: detail({ reserved: [{ position: 5, card: sol, fill_copy: null }] }),
    })
    await gaps.reserve(sol)
    expect(mocks.reserve).toHaveBeenCalledWith(
      expect.objectContaining({ items: [{ card_id: 'sol', position: 5 }] }),
    )
    expect(gaps.target.value).toBe(6)
  })

  it('reserves an aimed cover pocket, then steps round the cover past a reserved pocket', async () => {
    const cover = { cover_slots: 3 }
    const gaps = setup(detail({ ...cover }))
    // Aimed nowhere, a gap goes to the pages — never the cover.
    gaps.aim()
    expect(gaps.target.value).toBe(0)
    gaps.aim(-1)
    mocks.reserve.mockResolvedValue({
      positions: [-1],
      binder: detail({
        ...cover,
        reserved: [
          { position: -1, card: sol, fill_copy: null },
          { position: -2, card: drake, fill_copy: null },
        ],
      }),
    })
    await gaps.reserve(sol)
    expect(mocks.reserve).toHaveBeenCalledWith(
      expect.objectContaining({ items: [{ card_id: 'sol', position: -1 }] }),
    )
    expect(gaps.notice.value).toBe('Reserved cover pocket 1 for Sol Ring.')
    // Pocket 2 is reserved for another card: taken, like a page gap.
    expect(gaps.target.value).toBe(-3)

    // The cover full, the run falls back to the first free page slot.
    gaps.aim(-3)
    mocks.reserve.mockResolvedValue({
      positions: [-3],
      binder: detail({
        ...cover,
        reserved: [
          { position: -1, card: sol, fill_copy: null },
          { position: -2, card: drake, fill_copy: null },
          { position: -3, card: sol, fill_copy: null },
        ],
      }),
    })
    await gaps.reserve(sol)
    expect(gaps.target.value).toBe(0)
  })

  it('reports an error and keeps the target', async () => {
    const gaps = setup(detail())
    gaps.aim(3)
    mocks.reserve.mockRejectedValueOnce(new ApiError('slot 4 is already filled', 409))
    expect(await gaps.reserve(sol)).toBe(false)
    expect(gaps.error.value).toBe('slot 4 is already filled')
    expect(gaps.notice.value).toBe('')
    expect(gaps.target.value).toBe(3)
  })

  it('refuses without a request when the binder is full', async () => {
    const gaps = setup(detail())
    gaps.target.value = null
    expect(await gaps.reserve(sol)).toBe(false)
    expect(gaps.error.value).toBe('This binder is full.')
    expect(mocks.reserve).not.toHaveBeenCalled()
  })
})
