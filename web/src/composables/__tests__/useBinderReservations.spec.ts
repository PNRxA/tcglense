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
}))

vi.mock('@/composables/binderQueries', async () => {
  const { ref } = await import('vue')
  return {
    usePlaceBinderCardsMutation: () => ({ mutateAsync: mocks.place, isPending: ref(false) }),
    useClearReservationMutation: () => ({ mutateAsync: mocks.clear, isPending: ref(false) }),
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
    },
    slots: [],
    reserved: [{ position: 7, card: drake }],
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
    const reserved = [{ position: 7, card: both }]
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
})
