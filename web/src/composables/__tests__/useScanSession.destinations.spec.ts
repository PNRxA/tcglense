import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { defineComponent, ref, type Ref } from 'vue'
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils'
import { useScanSession } from '@/composables/useScanSession'
import { ScanCommitError, type ScanReceipt } from '@/composables/scan/types'
import type { ScanDestinationKey } from '@/lib/scanDestination'
import { makeCard } from '@/test/fixtures'
import type { Card, CollectionQuantities } from '@/lib/api'

// The session behaviours that depend on where it writes: the wish list through its own seam,
// a binder/deck's additive counts, a linked binder's explicit consent, a gaps-only miss staying
// tentative, and a destination switch committing the tentative card to the OLD place first.

const m = vi.hoisted(() => ({
  picker: {} as Record<string, unknown>,
  collectionEntry: {} as Record<string, unknown>,
  wishlistEntry: {} as Record<string, unknown>,
  saveCollection: vi.fn<(vars: unknown) => Promise<void>>(),
  saveWishlist: vi.fn<(vars: unknown) => Promise<void>>(),
  binderCommit: vi.fn<(...args: unknown[]) => Promise<ScanReceipt>>(),
  binderUndo: vi.fn<(receipt: unknown) => Promise<unknown>>(),
  scan: vi.fn<(...args: unknown[]) => Promise<unknown>>(),
}))

vi.mock('@/composables/usePrintings', () => ({ usePrintingPicker: () => m.picker }))
vi.mock('@/composables/useScan', () => ({ useScanMutation: () => ({ mutateAsync: m.scan }) }))
vi.mock('@/composables/useCollection', async () => {
  const { ref } = await import('vue')
  return {
    useCollectionEntryQuery: () => m.collectionEntry,
    useSetCollectionEntryMutation: () => ({ isPending: ref(false), mutateAsync: m.saveCollection }),
  }
})
vi.mock('@/composables/useWishlist', async () => {
  const { ref } = await import('vue')
  return {
    useWishlistEntryQuery: () => m.wishlistEntry,
    useSetWishlistEntryMutation: () => ({ isPending: ref(false), mutateAsync: m.saveWishlist }),
  }
})
vi.mock('@/composables/useDecks', async () => {
  const { ref } = await import('vue')
  return { useDeckQuery: () => ({ data: ref(undefined) }) }
})
vi.mock('@/composables/scan/binderScanQueries', async () => {
  const { ref } = await import('vue')
  return { useScanBinderQuery: () => ({ data: ref(undefined) }) }
})
vi.mock('@/composables/scan/binderWriter', async () => {
  const { ref } = await import('vue')
  return {
    useBinderScanWriter: () => ({
      writer: { mode: 'additive', commit: m.binderCommit },
      undo: m.binderUndo,
      pending: ref(false),
    }),
  }
})
vi.mock('@/composables/scan/deckWriter', async () => {
  const { ref } = await import('vue')
  return {
    useDeckScanWriter: () => ({
      writer: { mode: 'additive', commit: vi.fn<(...args: unknown[]) => Promise<unknown>>() },
      undo: vi.fn<(receipt: unknown) => Promise<unknown>>(),
      pending: ref(false),
    }),
  }
})

const sol = makeCard('sol', { name: 'Sol Ring' })
const BINDER: ScanDestinationKey = { kind: 'binder', binderId: 3, gapsOnly: false }

function entryQuery(data: CollectionQuantities) {
  return {
    data: ref(data),
    isSuccess: ref(true),
    isFetching: ref(false),
    isError: ref(false),
    refetch: vi.fn<() => Promise<void>>(),
  }
}

function binderReceipt(): ScanReceipt {
  return {
    kind: 'binder',
    game: 'mtg',
    binderId: 3,
    cardId: 'sol',
    placed: [{ position: 0, foil: false }],
    addedToCollection: { quantity: 0, foil_quantity: 0 },
    gaps: [],
  }
}

let wrapper: VueWrapper | undefined
let session: ReturnType<typeof useScanSession>
let destination: Ref<ScanDestinationKey>
let invalid: Ref<boolean>

async function mountOn(key: ScanDestinationKey) {
  destination = ref(key)
  invalid = ref(false)
  const Host = defineComponent({
    setup() {
      session = useScanSession(ref('mtg'), destination, { destinationInvalid: invalid })
      return () => null
    },
  })
  wrapper = mount(Host)
}

async function capture() {
  m.scan.mockResolvedValue({ data: [{ card: sol, distance: 0 }] })
  const outcome = await session.handleCapture({
    fingerprints: [new Uint8Array(32)],
    printingFingerprints: [],
    setText: '',
    foil: false,
    fresh: false,
  })
  await flushPromises()
  return outcome
}

beforeEach(() => {
  Object.assign(m.picker, {
    printings: ref<Card[]>([sol]),
    total: ref(1),
    hasNextPage: ref(false),
    isPending: ref(false),
    isFetching: ref(false),
    isFetchingNextPage: ref(false),
    failed: ref(false),
    filter: ref(''),
    filteredPrintings: ref([sol]),
    loadMore: vi.fn<() => Promise<void>>(),
    refetch: vi.fn<() => Promise<void>>(),
  })
  Object.assign(m.collectionEntry, entryQuery({ quantity: 1, foil_quantity: 0 }))
  Object.assign(m.wishlistEntry, entryQuery({ quantity: 2, foil_quantity: 0 }))
  m.saveCollection.mockResolvedValue(undefined)
  m.saveWishlist.mockResolvedValue(undefined)
  m.binderCommit.mockResolvedValue(binderReceipt())
  m.binderUndo.mockResolvedValue({ done: true, problems: [] })
})

afterEach(() => {
  wrapper?.unmount()
  wrapper = undefined
  vi.clearAllMocks()
})

describe('useScanSession — wish list', () => {
  it('seeds off the wanted count and writes through the wish list seam', async () => {
    await mountOn({ kind: 'wishlist' })
    await capture()
    expect(session.owned.value).toEqual({ quantity: 2, foil_quantity: 0 })
    expect(session.target.quantity).toBe(3)

    await session.confirmCurrent()
    expect(m.saveWishlist).toHaveBeenCalledExactlyOnceWith({
      game: 'mtg',
      id: 'sol',
      quantity: 3,
      foil_quantity: 0,
    })
    expect(m.saveCollection).not.toHaveBeenCalled()
    expect(session.log.value[0]?.destination.name).toBe('Wish list')
  })
})

describe('useScanSession — binder', () => {
  it('proposes the scanned copy to place, not an absolute total, and never writes it twice', async () => {
    await mountOn(BINDER)
    await capture()
    expect(session.countMode.value).toBe('additive')
    expect(session.owned.value).toEqual({ quantity: 0, foil_quantity: 0 })
    expect(session.target.quantity).toBe(1)

    expect(await session.commitCurrent()).toBe(true)
    expect(m.binderCommit).toHaveBeenCalledExactlyOnceWith(
      sol,
      { quantity: 1, foil_quantity: 0 },
      { quantity: 0, foil_quantity: 0 },
      { addToCollection: false },
    )
    expect(await session.commitCurrent()).toBe(false)
    expect(m.binderCommit).toHaveBeenCalledOnce()
    expect(session.log.value[0]).toMatchObject({ quantity: 1, mode: 'additive' })
  })

  it('asks before adding to the collection, and only the yes resends with the flag', async () => {
    m.binderCommit.mockRejectedValueOnce(
      new ScanCommitError('not_in_collection', "Your collection doesn't cover Sol Ring."),
    )
    await mountOn(BINDER)
    await capture()

    await session.confirmCurrent()
    expect(session.commitProblem.value?.code).toBe('not_in_collection')
    expect(session.match.value).not.toBeNull()
    expect(session.log.value).toHaveLength(0)

    await session.approveCollectionAdd()
    expect(m.binderCommit).toHaveBeenCalledTimes(2)
    expect(m.binderCommit.mock.calls[1]?.[3]).toEqual({ addToCollection: true })
    expect(session.match.value).toBeNull()
    expect(session.log.value).toHaveLength(1)
    expect(session.commitProblem.value).toBeNull()
  })

  it('a "Not now" keeps the card tentative and asks again on the next attempt', async () => {
    m.binderCommit.mockRejectedValue(new ScanCommitError('not_in_collection', 'uncovered'))
    await mountOn(BINDER)
    await capture()
    await session.confirmCurrent()
    session.declineCollectionAdd()
    expect(session.commitProblem.value).toBeNull()
    expect(session.match.value).not.toBeNull()

    await session.confirmCurrent()
    expect(
      m.binderCommit.mock.calls.every(
        (call) => !(call[3] as { addToCollection: boolean }).addToCollection,
      ),
    ).toBe(true)
  })

  it('sends every placement with the flag while the session switch is on', async () => {
    await mountOn(BINDER)
    session.addToCollection.value = true
    await capture()
    await session.confirmCurrent()
    expect(m.binderCommit.mock.calls[0]?.[3]).toEqual({ addToCollection: true })
  })

  it('keeps a card with no reserved gap tentative, and the next scan does not drop it', async () => {
    m.binderCommit.mockRejectedValue(
      new ScanCommitError('no_reserved_gap', 'No gap is reserved for Sol Ring in Trade binder.'),
    )
    await mountOn({ ...BINDER, gapsOnly: true })
    await capture()
    await session.confirmCurrent()
    expect(session.commitProblem.value).toEqual({
      code: 'no_reserved_gap',
      message: 'No gap is reserved for Sol Ring in Trade binder.',
    })
    expect(session.match.value?.name).toBe('Sol Ring')

    m.scan.mockResolvedValue({ data: [{ card: makeCard('elf', { name: 'Elf' }), distance: 0 }] })
    const outcome = await session.handleCapture({
      fingerprints: [new Uint8Array(32)],
      printingFingerprints: [],
      setText: '',
      foil: false,
      fresh: false,
    })
    expect(outcome).toBe('refused')
    expect(session.match.value?.name).toBe('Sol Ring')
  })
})

describe('useScanSession — switching destination', () => {
  it('commits the tentative card to the old destination first', async () => {
    await mountOn({ kind: 'collection' })
    await capture()
    expect(await session.switchDestination(BINDER)).toBe(true)
    expect(m.saveCollection).toHaveBeenCalledExactlyOnceWith({
      game: 'mtg',
      id: 'sol',
      quantity: 2,
      foil_quantity: 0,
    })
    expect(m.binderCommit).not.toHaveBeenCalled()
    expect(destination.value).toEqual(BINDER)
    expect(session.match.value).toBeNull()
    expect(session.log.value[0]?.destination.name).toBe('Collection')
  })

  it('stays put, with the error, when that save fails', async () => {
    m.saveCollection.mockRejectedValue(new Error('offline'))
    await mountOn({ kind: 'collection' })
    await capture()
    expect(await session.switchDestination({ kind: 'wishlist' })).toBe(false)
    expect(destination.value).toEqual({ kind: 'collection' })
    expect(session.commitError.value).toBe(true)
    expect(session.match.value).not.toBeNull()
  })

  it('resets the collection switch when the binder changes, not when gaps-only flips', async () => {
    await mountOn(BINDER)
    session.addToCollection.value = true
    await session.switchDestination({ ...BINDER, gapsOnly: true })
    expect(session.addToCollection.value).toBe(true)
    await session.switchDestination({ kind: 'binder', binderId: 4, gapsOnly: false })
    expect(session.addToCollection.value).toBe(false)
  })

  it('undoes an entry in the place it went to, after the session moved on', async () => {
    await mountOn({ kind: 'collection' })
    await capture()
    await session.switchDestination(BINDER)
    m.saveCollection.mockClear()

    expect(await session.undo(0)).toBe(true)
    expect(m.saveCollection).toHaveBeenCalledExactlyOnceWith({
      game: 'mtg',
      id: 'sol',
      quantity: 1,
      foil_quantity: 0,
    })
    expect(m.binderUndo).not.toHaveBeenCalled()
    expect(session.log.value).toHaveLength(0)
  })

  it('shows what a binder undo could not reverse', async () => {
    m.binderUndo.mockResolvedValue({ done: true, problems: ["Couldn't reserve the gap again."] })
    await mountOn(BINDER)
    await capture()
    await session.confirmCurrent()
    expect(await session.undo(0)).toBe(true)
    expect(m.binderUndo).toHaveBeenCalledExactlyOnceWith(binderReceipt())
    expect(session.undoProblems.value).toEqual(["Couldn't reserve the gap again."])
  })
})

describe('useScanSession — add by name into a binder', () => {
  it('starts a tentative match that commits through the same path, labelled manual', async () => {
    await mountOn(BINDER)
    expect(await session.startNamedMatch('Sol Ring')).toBe(true)
    await flushPromises()
    expect(session.match.value).toMatchObject({ name: 'Sol Ring', source: 'manual' })
    expect(m.binderCommit).not.toHaveBeenCalled()

    await session.confirmCurrent()
    expect(m.binderCommit).toHaveBeenCalledOnce()
    expect(m.saveCollection).not.toHaveBeenCalled()
    expect(session.log.value[0]?.source).toBe('manual')
  })
})

describe('useScanSession — consent is bound to the refused card', () => {
  async function refused() {
    m.binderCommit.mockRejectedValueOnce(
      new ScanCommitError('not_in_collection', "Your collection doesn't cover Sol Ring."),
    )
    await mountOn(BINDER)
    await capture()
    await session.confirmCurrent()
    expect(session.commitProblem.value?.code).toBe('not_in_collection')
  }

  it('drops the question when the counts change, so the yes never covers another write', async () => {
    await refused()
    session.adjust('foil_quantity', 1)
    await flushPromises()
    expect(session.commitProblem.value).toBeNull()

    await session.approveCollectionAdd()
    expect(m.binderCommit).toHaveBeenCalledOnce()
  })

  it('drops the question when the printing changes', async () => {
    const other = makeCard('sol-2', { name: 'Sol Ring' })
    ;(m.picker.printings as Ref<Card[]>).value = [sol, other]
    await refused()
    session.selectId('sol-2')
    await flushPromises()
    expect(session.commitProblem.value).toBeNull()
  })

  it('refuses to send add_to_collection for a panel edited before the question was dropped', async () => {
    await refused()
    // Edited and approved in the same tick, before the watcher runs.
    session.target.quantity = 3
    await session.approveCollectionAdd()
    expect(m.binderCommit).toHaveBeenCalledOnce()
    expect(session.commitProblem.value).toBeNull()

    // The next commit asks again — for the three copies now on screen, without the flag.
    m.binderCommit.mockRejectedValueOnce(new ScanCommitError('not_in_collection', 'uncovered'))
    await session.confirmCurrent()
    expect(m.binderCommit.mock.calls[1]?.[1]).toEqual({ quantity: 3, foil_quantity: 0 })
    expect(m.binderCommit.mock.calls[1]?.[3]).toEqual({ addToCollection: false })
    expect(session.commitProblem.value?.code).toBe('not_in_collection')
  })
})

describe('useScanSession — part of a failed write landed', () => {
  it('logs what stayed with its receipt and retries only the rest', async () => {
    const landed = { ...binderReceipt(), placed: [{ position: 0, foil: false }] } as ScanReceipt
    m.binderCommit.mockRejectedValueOnce(
      new ScanCommitError('failed', "Couldn't place the last card.", {
        receipt: landed,
        counts: { quantity: 1, foil_quantity: 0 },
      }),
    )
    await mountOn(BINDER)
    await capture()
    session.adjust('foil_quantity', 1)

    await session.confirmCurrent()
    expect(session.commitProblem.value?.code).toBe('failed')
    expect(session.match.value).not.toBeNull()
    expect(session.log.value).toHaveLength(1)
    expect(session.log.value[0]).toMatchObject({ quantity: 1, foil_quantity: 0, receipt: landed })

    await session.confirmCurrent()
    expect(m.binderCommit.mock.calls[1]?.[1]).toEqual({ quantity: 0, foil_quantity: 1 })
    expect(session.log.value).toHaveLength(2)
  })
})

describe('useScanSession — a destination that no longer exists', () => {
  it('falls back to the collection without committing to the gone binder, keeping the card', async () => {
    await mountOn(BINDER)
    await capture()
    session.adjust('quantity', 1) // two copies pending

    invalid.value = true
    await flushPromises()
    expect(destination.value).toEqual({ kind: 'collection' })
    expect(m.binderCommit).not.toHaveBeenCalled()
    expect(session.match.value?.name).toBe('Sol Ring')
    expect(session.destinationNotice.value).toContain('no longer available')
    // Re-seeded off the collection's baseline (1 held), the pending two copies carried over.
    expect(session.countMode.value).toBe('absolute')
    expect(session.owned.value).toEqual({ quantity: 1, foil_quantity: 0 })
    expect(session.target.quantity).toBe(3)

    await session.confirmCurrent()
    expect(m.saveCollection).toHaveBeenCalledExactlyOnceWith({
      game: 'mtg',
      id: 'sol',
      quantity: 3,
      foil_quantity: 0,
    })
    expect(session.log.value[0]?.destination.name).toBe('Collection')
  })

  it('retries once a locked session unlocks, after a commit to the gone binder failed', async () => {
    let reject!: (e: unknown) => void
    m.binderCommit.mockImplementationOnce(() => new Promise<ScanReceipt>((_, r) => (reject = r)))
    await mountOn(BINDER)
    await capture()
    const confirming = session.confirmCurrent()
    await flushPromises()
    expect(session.finalizing.value).toBe(true)

    invalid.value = true
    await flushPromises()
    expect(destination.value).toEqual(BINDER)

    reject(new ScanCommitError('refused', 'Binder not found'))
    await confirming
    await flushPromises()
    expect(destination.value).toEqual({ kind: 'collection' })
    expect(session.commitProblem.value).toBeNull()
    expect(session.match.value).not.toBeNull()
  })
})

describe('useScanSession — a quick-add save that lands after a destination switch', () => {
  it('is logged against the list it was written to, not the destination chosen now', async () => {
    await mountOn(BINDER)
    session.logManualEntry(
      {
        card: sol,
        quantity: 3,
        foil_quantity: 0,
        previous: { quantity: 2, foil_quantity: 0 },
      },
      'wishlist',
    )
    expect(session.log.value[0]).toMatchObject({
      source: 'manual',
      destination: { name: 'Wish list' },
      receipt: { kind: 'holdings', surface: 'wishlist', cardId: 'sol' },
    })
  })
})
