import { beforeEach, describe, expect, it, vi, type Mock } from 'vitest'
import { ref } from 'vue'
import { ApiError, type BinderDetail, type DeckDetail } from '@/lib/api'
import { makeCard } from '@/test/fixtures'
import { useHoldingsScanWriter } from '@/composables/scan/holdingsWriter'
import { useBinderScanWriter } from '@/composables/scan/binderWriter'
import { useDeckScanWriter } from '@/composables/scan/deckWriter'
import { ScanCommitError, type ScanReceipt } from '@/composables/scan/types'

// Each destination writer's commit + undo call sequence, against mocked mutations — the
// receipts are what the session log keeps, so a commit's receipt must be exactly what its own
// Undo reverses.

type AnyMock = Mock<(...args: never[]) => unknown>

const m = vi.hoisted(() => ({
  setCollection: vi.fn<(vars: unknown) => Promise<unknown>>(),
  setWishlist: vi.fn<(vars: unknown) => Promise<unknown>>(),
  place: vi.fn<(vars: unknown) => Promise<unknown>>(),
  remove: vi.fn<(vars: unknown) => Promise<unknown>>(),
  reserve: vi.fn<(vars: unknown) => Promise<unknown>>(),
  takeBack: vi.fn<(vars: unknown) => Promise<unknown>>(),
  fetchBinder: vi.fn<(game: string, id: number, staleTime?: number) => Promise<unknown>>(),
  setDeckCard: vi.fn<(vars: unknown) => Promise<unknown>>(),
  fetchQuery: vi.fn<(opts: unknown) => Promise<unknown>>(),
}))

const mutation = (fn: AnyMock) => ({ mutateAsync: fn, isPending: ref(false) })

vi.mock('@/composables/useCollection', () => ({
  useSetCollectionEntryMutation: () => mutation(m.setCollection as AnyMock),
}))
vi.mock('@/composables/useWishlist', () => ({
  useSetWishlistEntryMutation: () => mutation(m.setWishlist as AnyMock),
}))
vi.mock('@/composables/binderQueries', () => ({
  useRemoveBinderCardMutation: () => mutation(m.remove as AnyMock),
  useReserveBinderSlotsMutation: () => mutation(m.reserve as AnyMock),
}))
vi.mock('@/composables/scan/binderScanQueries', () => ({
  useScanPlaceMutation: () => mutation(m.place as AnyMock),
  useTakeBackCollectionCopiesMutation: () => mutation(m.takeBack as AnyMock),
  useFetchBinder: () => m.fetchBinder,
}))
vi.mock('@/composables/useDecks', () => ({
  useSetDeckCardMutation: () => mutation(m.setDeckCard as AnyMock),
}))
vi.mock('@tanstack/vue-query', () => ({
  useQueryClient: () => ({ fetchQuery: m.fetchQuery }),
}))
vi.mock('@/stores/auth', () => ({
  useAuthStore: () => ({ authFetch: vi.fn<(call: unknown) => Promise<unknown>>() }),
}))

const sol = makeCard('sol', { name: 'Sol Ring', type_line: 'Artifact' })
const elf = makeCard('elf', { name: 'Llanowar Elves', type_line: 'Creature — Elf Druid' })

function binderDetail(over: Partial<BinderDetail> = {}): BinderDetail {
  return {
    id: 3,
    game: 'mtg',
    name: 'Trade binder',
    description: null,
    color: '#123456',
    rows: 3,
    cols: 3,
    cover_slots: 0,
    linked: true,
    is_public: false,
    handle: null,
    summary: {} as BinderDetail['summary'],
    slots: [],
    reserved: [],
    created_at: '',
    updated_at: '',
    ...over,
  }
}

beforeEach(() => {
  vi.clearAllMocks()
  m.remove.mockResolvedValue(undefined)
  m.reserve.mockResolvedValue(undefined)
  m.takeBack.mockResolvedValue(undefined)
})

describe('holdings writer', () => {
  it('writes absolute counts on its own surface and undoes back to the previous counts', async () => {
    const { writer, undo } = useHoldingsScanWriter('wishlist', ref('mtg'))
    m.setWishlist.mockResolvedValue(undefined)
    const receipt = await writer.commit(
      sol,
      { quantity: 3, foil_quantity: 0 },
      { quantity: 2, foil_quantity: 0 },
      { addToCollection: false },
    )
    expect(m.setWishlist).toHaveBeenCalledExactlyOnceWith({
      game: 'mtg',
      id: 'sol',
      quantity: 3,
      foil_quantity: 0,
    })
    expect(m.setCollection).not.toHaveBeenCalled()
    expect(receipt).toMatchObject({ kind: 'holdings', surface: 'wishlist' })

    await undo(receipt as Extract<ScanReceipt, { kind: 'holdings' }>)
    expect(m.setWishlist).toHaveBeenLastCalledWith({
      game: 'mtg',
      id: 'sol',
      quantity: 2,
      foil_quantity: 0,
    })
  })

  it('reports a failed write as a commit error', async () => {
    const { writer } = useHoldingsScanWriter('collection', ref('mtg'))
    m.setCollection.mockRejectedValue(new Error('offline'))
    await expect(
      writer.commit(
        sol,
        { quantity: 1, foil_quantity: 0 },
        { quantity: 0, foil_quantity: 0 },
        {
          addToCollection: false,
        },
      ),
    ).rejects.toMatchObject({ code: 'failed' })
  })
})

describe('binder writer', () => {
  function makeWriter(gapsOnly = false) {
    return useBinderScanWriter(ref('mtg'), ref(3), ref(gapsOnly), ref('Trade binder'))
  }

  it('places position-less copies and records the gap each one consumed', async () => {
    m.fetchBinder.mockResolvedValue(
      binderDetail({ reserved: [{ position: 7, card: sol, fill_copy: null }] }),
    )
    m.place.mockResolvedValue({
      positions: [7, 0],
      added_to_collection: 1,
      binder: binderDetail(),
    })
    const { writer } = makeWriter()
    const receipt = await writer.commit(
      sol,
      { quantity: 2, foil_quantity: 0 },
      {
        quantity: 0,
        foil_quantity: 0,
      },
      { addToCollection: true },
    )

    expect(m.place).toHaveBeenCalledExactlyOnceWith({
      game: 'mtg',
      binderId: 3,
      body: {
        items: [
          { card_id: 'sol', foil: false },
          { card_id: 'sol', foil: false },
        ],
        add_to_collection: true,
      },
    })
    expect(receipt).toEqual({
      kind: 'binder',
      game: 'mtg',
      binderId: 3,
      cardId: 'sol',
      placed: [
        { position: 7, foil: false },
        { position: 0, foil: false },
      ],
      addedToCollection: { quantity: 1, foil_quantity: 0 },
      gaps: [{ position: 7, cardId: 'sol' }],
    })
    // The gap snapshot Undo re-reserves from is read fresh (no staleTime window).
    expect(m.fetchBinder).toHaveBeenCalledExactlyOnceWith('mtg', 3)
  })

  it('never sends add_to_collection to a standalone binder, and sends reserved_only for gaps', async () => {
    m.fetchBinder.mockResolvedValue(binderDetail({ linked: false }))
    m.place.mockResolvedValue({ positions: [2], added_to_collection: 0, binder: binderDetail() })
    await makeWriter(true).writer.commit(
      sol,
      { quantity: 0, foil_quantity: 1 },
      {
        quantity: 0,
        foil_quantity: 0,
      },
      { addToCollection: true },
    )
    expect(m.place).toHaveBeenCalledExactlyOnceWith({
      game: 'mtg',
      binderId: 3,
      body: { items: [{ card_id: 'sol', foil: true }], reserved_only: true },
    })
  })

  it.each([
    ['not_in_collection', 'not_in_collection'],
    ['no_reserved_gap', 'no_reserved_gap'],
  ])('turns a 422 %s into its commit error code', async (code, expected) => {
    m.fetchBinder.mockResolvedValue(binderDetail())
    m.place.mockRejectedValue(new ApiError('nope', 422, code))
    const error = await makeWriter()
      .writer.commit(
        sol,
        { quantity: 1, foil_quantity: 0 },
        { quantity: 0, foil_quantity: 0 },
        {
          addToCollection: false,
        },
      )
      .catch((e: unknown) => e)
    expect(error).toBeInstanceOf(ScanCommitError)
    expect((error as ScanCommitError).code).toBe(expected)
  })

  it('shows a refusal with its reason as refused, and only a transport/5xx as failed', async () => {
    m.fetchBinder.mockResolvedValue(binderDetail())
    const commit = () =>
      makeWriter()
        .writer.commit(
          sol,
          { quantity: 1, foil_quantity: 0 },
          { quantity: 0, foil_quantity: 0 },
          { addToCollection: false },
        )
        .catch((e: unknown) => e as ScanCommitError)

    m.place.mockRejectedValueOnce(new ApiError('The binder is full.', 422, 'binder_full'))
    expect(await commit()).toMatchObject({ code: 'refused', message: 'The binder is full.' })

    m.place.mockRejectedValueOnce(new ApiError('Binder not found', 404))
    expect(await commit()).toMatchObject({ code: 'refused', message: 'Binder not found' })

    m.place.mockRejectedValueOnce(new ApiError('Service unavailable', 503))
    expect(await commit()).toMatchObject({ code: 'failed' })

    m.place.mockRejectedValueOnce(new TypeError('Failed to fetch'))
    expect(await commit()).toMatchObject({ code: 'failed' })

    m.place.mockRejectedValueOnce(new ApiError('Too many requests', 429))
    expect(await commit()).toMatchObject({ code: 'failed' })
  })

  it('hands back what a rollback could not reverse, as its own receipt, instead of dropping it', async () => {
    m.fetchBinder.mockResolvedValueOnce(binderDetail()).mockResolvedValueOnce(
      binderDetail({
        slots: [
          { position: 0, foil: false, card: sol, price_usd: null, missing_from_collection: false },
        ],
      }),
    )
    m.place
      .mockResolvedValueOnce({ positions: [0], added_to_collection: 1, binder: binderDetail() })
      .mockRejectedValueOnce(new ApiError('Service unavailable', 503))
    m.remove.mockRejectedValueOnce(new Error('offline'))
    const error = (await makeWriter()
      .writer.commit(
        sol,
        { quantity: 1, foil_quantity: 1 },
        { quantity: 0, foil_quantity: 0 },
        { addToCollection: true },
      )
      .catch((e: unknown) => e)) as ScanCommitError

    expect(error.code).toBe('failed')
    expect(error.landed).toEqual({
      receipt: {
        kind: 'binder',
        game: 'mtg',
        binderId: 3,
        cardId: 'sol',
        placed: [{ position: 0, foil: false }],
        addedToCollection: { quantity: 1, foil_quantity: 0 },
        gaps: [],
      },
      counts: { quantity: 1, foil_quantity: 0 },
    })
    expect(error.message).toContain('One copy stayed in Trade binder')
    expect(error.message).toContain("Couldn't empty")
    // The copy still sits in its slot, so the copy it added to the collection is kept too.
    expect(m.takeBack).not.toHaveBeenCalled()
  })

  it('hands back everything that landed when the rollback cannot even read the binder', async () => {
    m.fetchBinder.mockResolvedValueOnce(binderDetail()).mockRejectedValueOnce(new Error('offline'))
    m.place
      .mockResolvedValueOnce({ positions: [4], added_to_collection: 0, binder: binderDetail() })
      .mockRejectedValueOnce(new ApiError('nope', 422, 'not_in_collection'))
    const error = (await makeWriter()
      .writer.commit(
        sol,
        { quantity: 1, foil_quantity: 1 },
        { quantity: 0, foil_quantity: 0 },
        { addToCollection: false },
      )
      .catch((e: unknown) => e)) as ScanCommitError
    expect(error.code).toBe('not_in_collection')
    expect(error.landed?.receipt).toMatchObject({ placed: [{ position: 4, foil: false }] })
    expect(error.landed?.counts).toEqual({ quantity: 1, foil_quantity: 0 })
  })

  it('rolls the first finish back when the second is refused, so a commit is all or nothing', async () => {
    m.fetchBinder.mockResolvedValueOnce(binderDetail()).mockResolvedValueOnce(
      binderDetail({
        slots: [
          { position: 0, foil: false, card: sol, price_usd: null, missing_from_collection: false },
        ],
      }),
    )
    m.place
      .mockResolvedValueOnce({ positions: [0], added_to_collection: 0, binder: binderDetail() })
      .mockRejectedValueOnce(new ApiError('nope', 422, 'not_in_collection'))
    const error = await makeWriter()
      .writer.commit(
        sol,
        { quantity: 1, foil_quantity: 1 },
        { quantity: 0, foil_quantity: 0 },
        {
          addToCollection: false,
        },
      )
      .catch((e: unknown) => e)
    expect((error as ScanCommitError).code).toBe('not_in_collection')
    // Fully reversed: nothing stayed, so nothing is handed back to log.
    expect((error as ScanCommitError).landed).toBeUndefined()
    expect(m.remove).toHaveBeenCalledExactlyOnceWith({ game: 'mtg', binderId: 3, position: 0 })
  })

  it('undo removes its slots, takes back added copies, then re-reserves the consumed gap', async () => {
    const calls: string[] = []
    m.remove.mockImplementation(async () => void calls.push('remove'))
    m.takeBack.mockImplementation(async () => void calls.push('takeBack'))
    m.reserve.mockImplementation(async () => void calls.push('reserve'))
    m.fetchBinder.mockResolvedValue(
      binderDetail({
        slots: [
          { position: 7, foil: false, card: sol, price_usd: null, missing_from_collection: false },
        ],
      }),
    )
    const result = await makeWriter().undo({
      kind: 'binder',
      game: 'mtg',
      binderId: 3,
      cardId: 'sol',
      placed: [{ position: 7, foil: false }],
      addedToCollection: { quantity: 1, foil_quantity: 0 },
      gaps: [{ position: 7, cardId: 'sol' }],
    })
    expect(result).toEqual({ done: true, problems: [] })
    expect(calls).toEqual(['remove', 'takeBack', 'reserve'])
    expect(m.fetchBinder).toHaveBeenCalledWith('mtg', 3)
    expect(m.takeBack).toHaveBeenCalledWith({
      game: 'mtg',
      id: 'sol',
      counts: { quantity: 1, foil_quantity: 0 },
    })
    expect(m.reserve).toHaveBeenCalledWith({
      game: 'mtg',
      binderId: 3,
      items: [{ card_id: 'sol', position: 7 }],
    })
  })

  it('leaves a slot that no longer holds the copy, and says so instead of pretending', async () => {
    m.fetchBinder.mockResolvedValue(
      binderDetail({
        slots: [
          { position: 7, foil: false, card: elf, price_usd: null, missing_from_collection: false },
        ],
      }),
    )
    const result = await makeWriter().undo({
      kind: 'binder',
      game: 'mtg',
      binderId: 3,
      cardId: 'sol',
      placed: [{ position: 7, foil: false }],
      addedToCollection: { quantity: 1, foil_quantity: 0 },
      gaps: [{ position: 7, cardId: 'sol' }],
    })
    expect(m.remove).not.toHaveBeenCalled()
    expect(m.takeBack).not.toHaveBeenCalled()
    expect(m.reserve).not.toHaveBeenCalled()
    expect(result.problems.length).toBeGreaterThan(0)
  })
})

describe('deck writer', () => {
  function deck(rows: DeckDetail['cards'] = []): DeckDetail {
    return {
      id: 5,
      name: 'Elves',
      sections: [
        { id: 1, name: 'Commander', position: 0, is_maybeboard: false },
        { id: 2, name: 'Creatures', position: 1, is_maybeboard: false },
        { id: 3, name: 'Maybeboard', position: 2, is_maybeboard: true },
      ],
      cards: rows,
    } as unknown as DeckDetail
  }

  it('adds copies on top of a fresh read, filed by type like the deck add box', async () => {
    m.fetchQuery.mockResolvedValue(
      deck([{ card: elf, section_id: 2, quantity: 2, foil_quantity: 1 }]),
    )
    m.setDeckCard.mockResolvedValue(undefined)
    const { writer } = useDeckScanWriter(ref('mtg'), ref(5), ref('auto'), ref('Elves'))
    const receipt = await writer.commit(
      elf,
      { quantity: 1, foil_quantity: 0 },
      {
        quantity: 0,
        foil_quantity: 0,
      },
      { addToCollection: false },
    )
    expect(m.setDeckCard).toHaveBeenCalledExactlyOnceWith({
      game: 'mtg',
      deckId: 5,
      sectionId: 2,
      id: 'elf',
      quantity: 3,
      foil_quantity: 1,
    })
    expect(receipt).toMatchObject({ kind: 'deck', sectionId: 2, sectionName: 'Creatures' })
  })

  it('asks for a section when the automatic filing has no safe bucket', async () => {
    m.fetchQuery.mockResolvedValue(deck())
    const { writer } = useDeckScanWriter(ref('mtg'), ref(5), ref('auto'), ref('Elves'))
    await expect(
      writer.commit(
        sol,
        { quantity: 1, foil_quantity: 0 },
        { quantity: 0, foil_quantity: 0 },
        {
          addToCollection: false,
        },
      ),
    ).rejects.toMatchObject({ code: 'needs_section' })
    expect(m.setDeckCard).not.toHaveBeenCalled()
  })

  it('shows a refused deck write with the server reason, a lost connection as failed', async () => {
    const { writer } = useDeckScanWriter(ref('mtg'), ref(5), ref('2'), ref('Elves'))
    const commit = () =>
      writer
        .commit(
          elf,
          { quantity: 1, foil_quantity: 0 },
          { quantity: 0, foil_quantity: 0 },
          { addToCollection: false },
        )
        .catch((e: unknown) => e as ScanCommitError)

    m.fetchQuery.mockRejectedValueOnce(new ApiError('Deck not found', 404))
    expect(await commit()).toMatchObject({ code: 'refused', message: 'Deck not found' })

    m.fetchQuery.mockResolvedValueOnce(deck())
    m.setDeckCard.mockRejectedValueOnce(new ApiError('A deck holds at most 2000 cards.', 422))
    expect(await commit()).toMatchObject({
      code: 'refused',
      message: 'A deck holds at most 2000 cards.',
    })

    m.fetchQuery.mockResolvedValueOnce(deck())
    m.setDeckCard.mockRejectedValueOnce(new TypeError('Failed to fetch'))
    expect(await commit()).toMatchObject({ code: 'failed' })
  })

  it('files into a chosen section and undoes by taking the added copies back out', async () => {
    m.fetchQuery.mockResolvedValueOnce(deck())
    m.setDeckCard.mockResolvedValue(undefined)
    const { writer, undo } = useDeckScanWriter(ref('mtg'), ref(5), ref('3'), ref('Elves'))
    const receipt = await writer.commit(
      sol,
      { quantity: 1, foil_quantity: 0 },
      {
        quantity: 0,
        foil_quantity: 0,
      },
      { addToCollection: false },
    )
    expect(m.setDeckCard).toHaveBeenLastCalledWith(expect.objectContaining({ sectionId: 3 }))

    m.fetchQuery.mockResolvedValueOnce(
      deck([{ card: sol, section_id: 3, quantity: 2, foil_quantity: 0 }]),
    )
    const result = await undo(receipt as Extract<ScanReceipt, { kind: 'deck' }>)
    expect(result).toEqual({ done: true, problems: [] })
    expect(m.setDeckCard).toHaveBeenLastCalledWith({
      game: 'mtg',
      deckId: 5,
      sectionId: 3,
      id: 'sol',
      quantity: 1,
      foil_quantity: 0,
    })
  })
})
