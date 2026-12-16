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

function detail(): BinderDetail {
  return {
    id: 4,
    game: 'mtg',
    name: 'Set',
    description: null,
    color: '#64748b',
    rows: 3,
    cols: 3,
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
  }
}

function setup() {
  const b = ref(detail())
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
