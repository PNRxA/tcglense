import { beforeEach, describe, expect, it, vi } from 'vitest'
import { computed, ref } from 'vue'
import { useBinderPlacement } from '@/composables/useBinderPlacement'
import { ApiError, type BinderDetail, type BinderSlot } from '@/lib/api'
import { makeCard } from '@/test/fixtures'

// The placement flow and its consent step. Pinned: a placement aims at the chosen slot and
// then steps to the next free one; a linked binder's `not_in_collection` refusal (read off
// the stable code) parks the request for an explicit yes and never resends on its own; the
// yes resends the same item with `addToCollection`; a cancel drops it; any other error is
// just an error; a standalone binder never offers the step.

const mocks = vi.hoisted(() => ({ place: vi.fn<(vars: unknown) => Promise<unknown>>() }))

vi.mock('@/composables/binderQueries', async () => {
  const { ref } = await import('vue')
  return {
    usePlaceBinderCardsMutation: () => ({ mutateAsync: mocks.place, isPending: ref(false) }),
  }
})

const sol = makeCard('sol', { name: 'Sol Ring' })

function slot(position: number): BinderSlot {
  return { position, foil: false, card: sol, price_usd: null, missing_from_collection: false }
}

function detail(over: Partial<BinderDetail> = {}): BinderDetail {
  return {
    id: 4,
    game: 'mtg',
    name: 'Trades',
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
  const placement = useBinderPlacement(
    computed(() => 'mtg'),
    computed(() => b.value),
  )
  return { placement, b }
}

beforeEach(() => {
  mocks.place.mockReset()
})

describe('useBinderPlacement', () => {
  it('places at the aimed slot, then steps to the next free one', async () => {
    const { placement } = setup(detail({ slots: [slot(0), slot(2)] }))
    placement.aim(1)
    mocks.place.mockResolvedValue({
      positions: [1],
      added_to_collection: 0,
      binder: detail({ slots: [slot(0), slot(1), slot(2)] }),
    })
    expect(await placement.place(sol, true)).toBe('placed')
    expect(mocks.place).toHaveBeenCalledWith({
      game: 'mtg',
      binderId: 4,
      items: [{ card_id: 'sol', foil: true, position: 1 }],
      addToCollection: false,
    })
    expect(placement.target.value).toBe(3)
    expect(placement.notice.value).toContain('Sol Ring')
  })

  it('aims at the first free slot by default', () => {
    const { placement } = setup(detail({ slots: [slot(0), slot(1)] }))
    placement.aim()
    expect(placement.target.value).toBe(2)
  })

  it('asks before adding to the collection, and only resends on a yes', async () => {
    const { placement } = setup(detail())
    placement.aim(0)
    mocks.place.mockRejectedValueOnce(new ApiError('not covered', 422, 'not_in_collection'))
    expect(await placement.place(sol, false)).toBe('needs-confirm')
    expect(mocks.place).toHaveBeenCalledTimes(1)
    expect(placement.confirm.value).toEqual({ card: sol, foil: false, position: 0 })
    expect(placement.error.value).toBe('')

    mocks.place.mockResolvedValueOnce({
      positions: [0],
      added_to_collection: 1,
      binder: detail({ slots: [slot(0)] }),
    })
    expect(await placement.confirmAdd()).toBe('placed')
    expect(mocks.place).toHaveBeenLastCalledWith(
      expect.objectContaining({
        items: [{ card_id: 'sol', foil: false, position: 0 }],
        addToCollection: true,
      }),
    )
    expect(placement.confirm.value).toBeNull()
    expect(placement.notice.value).toContain('your collection')
  })

  it('drops the parked placement on cancel', async () => {
    const { placement } = setup(detail())
    mocks.place.mockRejectedValueOnce(new ApiError('not covered', 422, 'not_in_collection'))
    await placement.place(sol, false)
    placement.cancelConfirm()
    expect(placement.confirm.value).toBeNull()
    expect(await placement.confirmAdd()).toBe('failed')
    expect(mocks.place).toHaveBeenCalledTimes(1)
  })

  it('treats any other refusal — or a standalone binder — as a plain error', async () => {
    const { placement } = setup(detail())
    mocks.place.mockRejectedValueOnce(new ApiError('slot filled', 409))
    expect(await placement.place(sol, false)).toBe('failed')
    expect(placement.error.value).toBe('slot filled')
    expect(placement.confirm.value).toBeNull()

    const standalone = setup(detail({ linked: false }))
    mocks.place.mockRejectedValueOnce(new ApiError('x', 422, 'not_in_collection'))
    expect(await standalone.placement.place(sol, false)).toBe('failed')
    expect(standalone.placement.confirm.value).toBeNull()
  })

  it('leaves the slot to the server unless the user picked a pocket, and skips gaps', async () => {
    const drake = makeCard('drake', { name: 'Blue Drake' })
    const binder = detail({
      slots: [slot(0)],
      reserved: [{ position: 1, card: drake, fill_copy: null }],
    })
    const { placement } = setup(binder)
    placement.aim()
    // The gap at 1 is not free.
    expect(placement.target.value).toBe(2)
    // Not picked: no `position` — the server's rule (the printing's gap by grid identity, so a
    // foil-★ finds its base's, else the lowest free slot) decides, and the answer says where.
    mocks.place.mockResolvedValueOnce({ positions: [1], added_to_collection: 0, binder })
    await placement.place(drake, false)
    expect(mocks.place).toHaveBeenLastCalledWith(
      expect.objectContaining({ items: [{ card_id: 'drake', foil: false }] }),
    )
    expect(placement.notice.value).toContain('slot 2')
    // It went to its gap, not the target: the target stays.
    expect(placement.target.value).toBe(2)
    // A pocket the user chose wins over the gap.
    placement.aim(5)
    mocks.place.mockResolvedValueOnce({ positions: [5], added_to_collection: 0, binder })
    await placement.place(drake, false)
    expect(mocks.place).toHaveBeenLastCalledWith(
      expect.objectContaining({ items: [{ card_id: 'drake', foil: false, position: 5 }] }),
    )
    // …and a run continuing past the lowest free slot keeps its position too.
    expect(placement.target.value).toBe(6)
    mocks.place.mockResolvedValueOnce({ positions: [6], added_to_collection: 0, binder })
    await placement.place(sol, false)
    expect(mocks.place).toHaveBeenLastCalledWith(
      expect.objectContaining({ items: [{ card_id: 'sol', foil: false, position: 6 }] }),
    )
  })

  it('resends a position-less placement position-less on the yes', async () => {
    const { placement } = setup(detail())
    placement.aim()
    mocks.place.mockRejectedValueOnce(new ApiError('not covered', 422, 'not_in_collection'))
    expect(await placement.place(sol, false)).toBe('needs-confirm')
    expect(mocks.place.mock.calls[0]![0]).toMatchObject({
      items: [{ card_id: 'sol', foil: false }],
    })
    expect(placement.confirm.value).toEqual({ card: sol, foil: false, position: null })
    mocks.place.mockResolvedValueOnce({
      positions: [0],
      added_to_collection: 1,
      binder: detail({ slots: [slot(0)] }),
    })
    expect(await placement.confirmAdd()).toBe('placed')
    expect(mocks.place).toHaveBeenLastCalledWith(
      expect.objectContaining({ items: [{ card_id: 'sol', foil: false }], addToCollection: true }),
    )
    expect(placement.notice.value).toContain('slot 1')
  })

  it('a cover pocket goes out as its position, then steps along the cover', async () => {
    const { placement } = setup(detail({ cover_slots: 2, slots: [slot(0)] }))
    placement.aim(-1)
    mocks.place.mockResolvedValueOnce({
      positions: [-1],
      added_to_collection: 0,
      binder: detail({ cover_slots: 2, slots: [slot(-1), slot(0)] }),
    })
    expect(await placement.place(sol, false)).toBe('placed')
    expect(mocks.place).toHaveBeenLastCalledWith(
      expect.objectContaining({ items: [{ card_id: 'sol', foil: false, position: -1 }] }),
    )
    expect(placement.notice.value).toBe('Added Sol Ring to cover pocket 1.')
    expect(placement.target.value).toBe(-2)

    // The next pick is still explicit (never the server's position-less rule)…
    mocks.place.mockResolvedValueOnce({
      positions: [-2],
      added_to_collection: 0,
      binder: detail({ cover_slots: 2, slots: [slot(-2), slot(-1), slot(0)] }),
    })
    await placement.place(sol, false)
    expect(mocks.place).toHaveBeenLastCalledWith(
      expect.objectContaining({ items: [{ card_id: 'sol', foil: false, position: -2 }] }),
    )
    // …and a full cover falls back to the lowest free page slot, sent position-less.
    expect(placement.target.value).toBe(1)
    mocks.place.mockResolvedValueOnce({
      positions: [1],
      added_to_collection: 0,
      binder: detail({ cover_slots: 2, slots: [slot(-2), slot(-1), slot(0), slot(1)] }),
    })
    await placement.place(sol, false)
    expect(mocks.place).toHaveBeenLastCalledWith(
      expect.objectContaining({ items: [{ card_id: 'sol', foil: false }] }),
    )
  })

  it('steps past a reserved cover pocket after a cover placement', async () => {
    const drake = makeCard('drake', { name: 'Blue Drake' })
    const reserved = [{ position: -2, card: drake, fill_copy: null }]
    const { placement } = setup(detail({ cover_slots: 3, reserved }))
    placement.aim(-1)
    mocks.place.mockResolvedValueOnce({
      positions: [-1],
      added_to_collection: 0,
      binder: detail({ cover_slots: 3, slots: [slot(-1)], reserved }),
    })
    await placement.place(sol, false)
    // Pocket 2 waits for its own card: the run skips it.
    expect(placement.target.value).toBe(-3)
  })

  it('stays on the pages when a position-less card fills its reserved cover pocket', async () => {
    const reserved = [{ position: -1, card: sol, fill_copy: null }]
    const { placement } = setup(detail({ cover_slots: 2, slots: [slot(0)], reserved }))
    placement.aim()
    expect(placement.target.value).toBe(1)
    // The server's own rule puts the card in its gap on the cover…
    mocks.place.mockResolvedValueOnce({
      positions: [-1],
      added_to_collection: 0,
      binder: detail({ cover_slots: 2, slots: [slot(-1), slot(0)] }),
    })
    await placement.place(sol, false)
    expect(mocks.place).toHaveBeenLastCalledWith(
      expect.objectContaining({ items: [{ card_id: 'sol', foil: false }] }),
    )
    expect(placement.notice.value).toBe('Added Sol Ring to cover pocket 1.')
    // …and the run stays where the user was, never jumping to the cover.
    expect(placement.target.value).toBe(1)
  })

  it('"Add cards" never aims at the cover', () => {
    const { placement } = setup(detail({ cover_slots: 3 }))
    placement.aim()
    expect(placement.target.value).toBe(0)
  })
})
