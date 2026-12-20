import { beforeEach, describe, expect, it, vi } from 'vitest'
import { computed, ref } from 'vue'
import { useBinderReservations } from '@/composables/useBinderReservations'
import { ApiError, type BinderDetail } from '@/lib/api'
import { makeCard } from '@/test/fixtures'

// A gap's "Place this card" runs the ordinary placement at that slot (so a linked binder's
// collection yes applies unchanged); "Clear gap" / "Clear all gaps" are one mutation each.

const mocks = vi.hoisted(() => ({
  place: vi.fn<(vars: unknown) => Promise<unknown>>(),
  clear: vi.fn<(vars: unknown) => Promise<unknown>>(),
  fillAll: vi.fn<(vars: unknown) => Promise<unknown>>(),
}))

vi.mock('@/composables/binderQueries', async () => {
  const { ref } = await import('vue')
  return {
    usePlaceBinderCardsMutation: () => ({ mutateAsync: mocks.place, isPending: ref(false) }),
    useClearReservationMutation: () => ({ mutateAsync: mocks.clear, isPending: ref(false) }),
    useFillReservationsMutation: () => ({ mutateAsync: mocks.fillAll, isPending: ref(false) }),
  }
})

const drake = makeCard('drake', { name: 'Blue Drake' })
const both = makeCard('both', {
  name: 'Shiny Drake',
  prices: { usd: '0.25', usd_foil: '1.00', usd_etched: null, eur: null, tix: null },
})

function detail(over: Partial<BinderDetail> = {}): BinderDetail {
  return {
    id: 4,
    game: 'mtg',
    name: 'Set',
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
      reserved_count: 1,
      reserved_value_usd: null,
      reserved_unpriced_count: 1,
      fillable_count: 0,
    },
    slots: [],
    reserved: [{ position: 7, card: drake, fill_copy: null }],
    created_at: '2024-01-01T00:00:00Z',
    updated_at: '2024-01-01T00:00:00Z',
    ...over,
  }
}

function setup(over: Partial<BinderDetail> = {}) {
  const b = ref(detail(over))
  return useBinderReservations(
    computed(() => 'mtg'),
    computed(() => b.value),
  )
}

beforeEach(() => {
  mocks.place.mockReset()
  mocks.clear.mockReset()
  mocks.fillAll.mockReset()
})

describe('useBinderReservations', () => {
  it('places the gap’s own card at its slot, and asks before adding to the collection', async () => {
    const gaps = setup()
    mocks.place.mockRejectedValueOnce(new ApiError('not covered', 422, 'not_in_collection'))
    await gaps.fill(7)
    expect(mocks.place).toHaveBeenCalledWith(
      expect.objectContaining({
        items: [{ card_id: 'drake', foil: false, position: 7 }],
        addToCollection: false,
      }),
    )
    expect(gaps.placement.confirm.value).toMatchObject({ card: drake, position: 7 })
  })

  it('tries the other finish once before asking, and asks for the finish first intended', async () => {
    const reserved = [{ position: 7, card: both, fill_copy: null }]
    // A free foil copy covers it: placed foil, no question.
    let gaps = setup({ reserved })
    mocks.place
      .mockRejectedValueOnce(new ApiError('not covered', 422, 'not_in_collection'))
      .mockResolvedValueOnce({ positions: [7], added_to_collection: 0, binder: detail() })
    await gaps.fill(7)
    expect(mocks.place.mock.calls.map((c) => (c[0] as { items: unknown }).items)).toEqual([
      [{ card_id: 'both', foil: false, position: 7 }],
      [{ card_id: 'both', foil: true, position: 7 }],
    ])
    expect(gaps.placement.confirm.value).toBeNull()
    expect(gaps.notice.value).toContain('foil Shiny Drake')

    // Neither finish covered: the yes is for the regular copy, and only it is resent.
    mocks.place.mockReset()
    gaps = setup({ reserved })
    mocks.place.mockRejectedValue(new ApiError('not covered', 422, 'not_in_collection'))
    await gaps.fill(7)
    expect(mocks.place).toHaveBeenCalledTimes(2)
    expect(gaps.placement.confirm.value).toEqual({ card: both, foil: false, position: 7 })
    mocks.place.mockReset()
    mocks.place.mockResolvedValueOnce({ positions: [7], added_to_collection: 1, binder: detail() })
    await gaps.placement.confirmAdd()
    expect(mocks.place).toHaveBeenCalledTimes(1)
    expect(mocks.place).toHaveBeenLastCalledWith(
      expect.objectContaining({
        items: [{ card_id: 'both', foil: false, position: 7 }],
        addToCollection: true,
      }),
    )

    // A standalone binder never retries (nothing to cover).
    mocks.place.mockReset()
    gaps = setup({ reserved, linked: false })
    mocks.place.mockRejectedValueOnce(new ApiError('nope', 409))
    await gaps.fill(7)
    expect(mocks.place).toHaveBeenCalledTimes(1)
  })

  it('places the copy the server named for the gap — another printing, at that slot', async () => {
    // The gap waits for the base; the dry run names a free foil ★ of it.
    const gaps = setup({
      reserved: [{ position: 7, card: drake, fill_copy: { card_id: 'drake-star', foil: true } }],
    })
    mocks.place.mockResolvedValueOnce({ positions: [7], added_to_collection: 0, binder: detail() })
    await gaps.fill(7)
    expect(mocks.place).toHaveBeenCalledTimes(1)
    expect(mocks.place).toHaveBeenCalledWith(
      expect.objectContaining({
        items: [{ card_id: 'drake-star', foil: true, position: 7 }],
        addToCollection: false,
      }),
    )
    expect(gaps.notice.value).toBe('Added foil Blue Drake to slot 8.')

    // The collection moved meanwhile: no other finish tried, the usual yes — for that copy.
    mocks.place.mockReset()
    mocks.place.mockRejectedValueOnce(new ApiError('not covered', 422, 'not_in_collection'))
    await gaps.fill(7)
    expect(mocks.place).toHaveBeenCalledTimes(1)
    expect(gaps.placement.confirm.value).toEqual({
      card: drake,
      cardId: 'drake-star',
      foil: true,
      position: 7,
    })
  })

  it('places a reserved cover pocket’s named copy at that pocket', async () => {
    const gaps = setup({
      cover_slots: 2,
      reserved: [{ position: -2, card: drake, fill_copy: { card_id: 'drake', foil: false } }],
    })
    mocks.place.mockResolvedValueOnce({ positions: [-2], added_to_collection: 0, binder: detail() })
    await gaps.fill(-2)
    expect(mocks.place).toHaveBeenCalledWith(
      expect.objectContaining({
        items: [{ card_id: 'drake', foil: false, position: -2 }],
        addToCollection: false,
      }),
    )
  })

  it('drops a stale placement error once a fill or clear succeeds', async () => {
    const gaps = setup()
    mocks.place.mockRejectedValueOnce(new ApiError('binder is full', 409))
    await gaps.fill(7)
    expect(gaps.error.value).toBe('binder is full')
    mocks.fillAll.mockResolvedValueOnce({
      filled: 1,
      remaining: 0,
      positions: [7],
      binder: detail(),
    })
    await gaps.fillAll()
    expect(gaps.error.value).toBe('')
    expect(gaps.placement.error.value).toBe('')
    expect(gaps.notice.value).toBe('Filled 1 gap from your collection.')

    mocks.place.mockRejectedValueOnce(new ApiError('binder is full', 409))
    await gaps.fill(7)
    mocks.clear.mockResolvedValueOnce(detail())
    await gaps.clear(7)
    expect(gaps.error.value).toBe('')
  })

  it('drops a stale clear error once a gap placement starts', async () => {
    const gaps = setup()
    mocks.clear.mockRejectedValueOnce(new ApiError('not reserved', 404))
    await gaps.clear(3)
    expect(gaps.error.value).toBe('not reserved')
    mocks.place.mockResolvedValueOnce({ positions: [7], added_to_collection: 0, binder: detail() })
    await gaps.fill(7)
    expect(gaps.error.value).toBe('')
    expect(gaps.notice.value).toBe('Added Blue Drake to slot 8.')
  })

  it('clears one gap or all of them', async () => {
    const gaps = setup()
    mocks.clear.mockResolvedValue(detail())
    gaps.clearAllOpen.value = true
    await gaps.clear(7)
    expect(mocks.clear).toHaveBeenLastCalledWith({ game: 'mtg', binderId: 4, position: 7 })
    await gaps.clear()
    expect(mocks.clear).toHaveBeenLastCalledWith({
      game: 'mtg',
      binderId: 4,
      position: undefined,
    })
    expect(gaps.clearAllOpen.value).toBe(false)
    mocks.clear.mockRejectedValueOnce(new ApiError('not reserved', 404))
    await gaps.clear(3)
    expect(gaps.error.value).toBe('not reserved')
  })

  it('fills every fillable gap in one request and says what happened', async () => {
    const gaps = setup({
      summary: {
        card_count: 0,
        value_usd: null,
        unpriced_count: 0,
        missing_count: 0,
        reserved_count: 3,
        reserved_value_usd: null,
        reserved_unpriced_count: 3,
        fillable_count: 2,
      },
    })
    expect(gaps.fillable.value).toBe(2)
    gaps.fillAllOpen.value = true
    mocks.fillAll.mockResolvedValueOnce({
      filled: 2,
      remaining: 1,
      positions: [3, 7],
      binder: detail(),
    })
    await gaps.fillAll()
    expect(mocks.fillAll).toHaveBeenCalledWith({ game: 'mtg', binderId: 4 })
    expect(gaps.fillAllOpen.value).toBe(false)
    expect(gaps.notice.value).toBe('Filled 2 gaps from your collection — 1 still reserved.')

    // Nothing left to fill (the collection moved since the count): said, not an error.
    mocks.fillAll.mockResolvedValueOnce({
      filled: 0,
      remaining: 1,
      positions: [],
      binder: detail(),
    })
    await gaps.fillAll()
    expect(gaps.notice.value).toContain('No gap could be filled')
    expect(gaps.error.value).toBe('')

    mocks.fillAll.mockRejectedValueOnce(new ApiError('standalone', 422))
    gaps.fillAllOpen.value = true
    await gaps.fillAll()
    expect(gaps.error.value).toBe('standalone')
    expect(gaps.fillAllOpen.value).toBe(false)
  })
})
