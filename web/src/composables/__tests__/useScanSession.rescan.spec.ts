import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { defineComponent, nextTick, ref, type Ref } from 'vue'
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils'
import { useScanSession } from '@/composables/useScanSession'
import type { ScanReceipt } from '@/composables/scan/types'
import type { ScanDestinationKey } from '@/lib/scanDestination'
import { makeCard } from '@/test/fixtures'
import { ApiError, type Card, type CollectionQuantities } from '@/lib/api'

// What a second look at the card on screen does — a better read of it, another physical copy,
// or an offer — plus how the set line settles the card's name and how a failed scan reads.

const m = vi.hoisted(() => ({
  picker: {} as Record<string, unknown>,
  collectionEntry: {} as Record<string, unknown>,
  save: vi.fn<(vars: unknown) => Promise<void>>(),
  binderCommit: vi.fn<(...args: unknown[]) => Promise<ScanReceipt>>(),
  scan: vi.fn<(...args: unknown[]) => Promise<unknown>>(),
}))

vi.mock('@/composables/usePrintings', () => ({ usePrintingPicker: () => m.picker }))
vi.mock('@/composables/useScan', () => ({ useScanMutation: () => ({ mutateAsync: m.scan }) }))
vi.mock('@/composables/useCollection', async () => {
  const { ref } = await import('vue')
  return {
    useCollectionEntryQuery: () => m.collectionEntry,
    useSetCollectionEntryMutation: () => ({ isPending: ref(false), mutateAsync: m.save }),
  }
})
vi.mock('@/composables/useWishlist', async () => {
  const { ref } = await import('vue')
  return {
    useWishlistEntryQuery: () => m.collectionEntry,
    useSetWishlistEntryMutation: () => ({
      isPending: ref(false),
      mutateAsync: vi.fn<(vars: unknown) => Promise<void>>(),
    }),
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
      undo: vi.fn<(receipt: unknown) => Promise<unknown>>(),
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

const bolt = (id: string, set_code: string, collector_number: string) =>
  makeCard(id, { name: 'Lightning Bolt', set_code, collector_number })
const m10 = bolt('m10', 'm10', '146')
const clu = bolt('clu', 'clu', '141')
const opt = makeCard('opt', { name: 'Opt', set_code: 'xln', collector_number: '65' })

type Ranked = Array<[Card, number]>
interface Shot {
  setText?: string
  foil?: boolean
  fresh?: boolean
  auto?: boolean
  canRetake?: boolean
}

let wrapper: VueWrapper | undefined
let session: ReturnType<typeof useScanSession>
let handsFree: Ref<boolean>
const pick = <T>(field: string) => m.picker[field] as Ref<T>

function mountOn(key: ScanDestinationKey = { kind: 'collection' }) {
  const Host = defineComponent({
    setup() {
      session = useScanSession(ref('mtg'), ref(key), { handsFree })
      return () => null
    },
  })
  wrapper = mount(Host)
}

async function shoot(
  ranked: Ranked,
  { setText = '', foil = false, fresh = false, auto, canRetake }: Shot = {},
) {
  m.scan.mockResolvedValueOnce({
    data: ranked.map(([card, distance]) => ({ card, distance, face_index: 0 })),
  })
  const outcome = await session.handleCapture(
    {
      fingerprints: [new Uint8Array(32)],
      printingFingerprints: [],
      setText,
      foil,
      fresh,
    },
    { auto, canRetake },
  )
  await flushPromises()
  return outcome
}

beforeEach(() => {
  handsFree = ref(false)
  Object.assign(m.picker, {
    printings: ref<Card[]>([m10, clu]),
    total: ref(2),
    hasNextPage: ref(false),
    isPending: ref(false),
    isFetching: ref(false),
    isFetchingNextPage: ref(false),
    failed: ref(false),
    filter: ref(''),
    filteredPrintings: ref([]),
    loadMore: vi.fn<() => Promise<void>>(),
    refetch: vi.fn<() => Promise<void>>(),
  })
  const owned = ref<CollectionQuantities>({ quantity: 2, foil_quantity: 0 })
  Object.assign(m.collectionEntry, {
    data: owned,
    isSuccess: ref(true),
    isFetching: ref(false),
    isError: ref(false),
    refetch: vi.fn<() => Promise<void>>(),
  })
  m.save.mockResolvedValue(undefined)
})

afterEach(() => {
  wrapper?.unmount()
  wrapper = undefined
  vi.resetAllMocks()
})

describe('useScanSession — the set line settles the name', () => {
  it('sends the hint, and lets an exact key win a near-tie', async () => {
    mountOn()
    await shoot(
      [
        [opt, 60],
        [clu, 66],
        [m10, 68],
      ],
      { setText: '146/249 R M10 EN' },
    )
    expect(m.scan).toHaveBeenCalledWith(
      expect.objectContaining({ setCode: 'M10', collectorNumber: '146' }),
    )
    expect(session.match.value?.name).toBe('Lightning Bolt')
    expect(session.selectedId.value).toBe('m10')
    // Still correctable: the closest look-alike leads the strip and is offered as a name.
    expect(session.candidates.value[0]?.card.id).toBe('opt')
    expect(session.match.value?.candidates).toEqual(['Lightning Bolt', 'Opt'])
  })
})

describe('useScanSession — a better read of the same card', () => {
  it('re-resolves an auto-picked printing, keeping one pending copy', async () => {
    mountOn()
    await shoot([
      [clu, 40],
      [m10, 42],
    ])
    expect(session.selectedId.value).toBe('clu')

    const outcome = await shoot(
      [
        [clu, 40],
        [m10, 42],
      ],
      { setText: '146/249 R M10 EN' },
    )
    expect(outcome).toBe('same')
    expect(session.selectedId.value).toBe('m10')
    expect(session.target).toEqual({ quantity: 3, foil_quantity: 0 })
    expect(m.save).not.toHaveBeenCalled()
  })

  it('never overrides a printing the user chose', async () => {
    mountOn()
    await shoot([[clu, 40]])
    session.selectId('clu')
    await shoot([[clu, 40]], { setText: '146/249 R M10 EN' })
    expect(session.selectedId.value).toBe('clu')
  })

  it('never overrides counts the user edited, foil star included', async () => {
    mountOn()
    await shoot([[clu, 40]])
    session.adjust('quantity', 2)
    await shoot([[clu, 40]], { setText: '146/249 R M10 EN', foil: true })
    expect(session.selectedId.value).toBe('clu')
    expect(session.target).toEqual({ quantity: 5, foil_quantity: 0 })
  })

  it('goes back to the printing it had when the pages it needs fail to load', async () => {
    mountOn()
    pick<boolean>('hasNextPage').value = true
    await shoot([[clu, 40]])
    expect(session.selectedId.value).toBe('clu')
    ;(m.picker.loadMore as ReturnType<typeof vi.fn>).mockImplementation(async () => {
      pick<boolean>('isFetchingNextPage').value = true
      await nextTick()
      pick<boolean>('failed').value = true
      pick<boolean>('isFetchingNextPage').value = false
    })
    await shoot([[clu, 40]], { setText: '146/249 R M10 EN' })
    expect(m.picker.loadMore).toHaveBeenCalled()
    expect(session.selectedId.value).toBe('clu')
    expect(session.ready.value).toBe(true)
    expect(session.target.quantity).toBe(3)
  })

  it('does not take a corrected name back while the same card is still in view', async () => {
    mountOn()
    await shoot([
      [opt, 40],
      [clu, 50],
    ])
    session.pickCandidate(clu)
    await flushPromises()
    expect(await shoot([[opt, 40]])).toBe('same')
    expect(session.match.value?.name).toBe('Lightning Bolt')
    expect(m.save).not.toHaveBeenCalled()
  })
})

describe('useScanSession — another copy', () => {
  it('hands-free, a fresh capture of the same printing is one more copy', async () => {
    handsFree.value = true
    mountOn()
    await shoot([[clu, 40]], { fresh: true })
    expect(await shoot([[clu, 41]], { fresh: true })).toBe('copy')
    expect(await shoot([[clu, 41]], { fresh: true, foil: true })).toBe('copy')
    expect(session.target).toEqual({ quantity: 4, foil_quantity: 1 })
    expect(session.pendingCopies.value).toBe(3)

    await session.confirmCurrent()
    expect(m.save).toHaveBeenCalledExactlyOnceWith({
      game: 'mtg',
      id: 'clu',
      quantity: 4,
      foil_quantity: 1,
    })
  })

  it('counts into a binder as copies to place', async () => {
    handsFree.value = true
    mountOn({ kind: 'binder', binderId: 3, gapsOnly: false })
    await shoot([[clu, 40]], { fresh: true })
    await shoot([[clu, 40]], { fresh: true })
    expect(session.target).toEqual({ quantity: 2, foil_quantity: 0 })
    m.binderCommit.mockResolvedValue({
      kind: 'binder',
      game: 'mtg',
      binderId: 3,
      cardId: 'clu',
      placed: [],
      addedToCollection: { quantity: 0, foil_quantity: 0 },
      gaps: [],
    })
    await session.confirmCurrent()
    expect(m.binderCommit.mock.calls[0]?.[1]).toEqual({ quantity: 2, foil_quantity: 0 })
  })

  it('hands-free, a clearly different printing is its own card', async () => {
    handsFree.value = true
    mountOn()
    await shoot([[clu, 40]], { fresh: true })
    const outcome = await shoot(
      [
        [clu, 40],
        [m10, 42],
      ],
      { fresh: true, setText: '146/249 R M10 EN' },
    )
    expect(outcome).toBe('matched')
    expect(m.save).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({ id: 'clu' }))
    expect(session.selectedId.value).toBe('m10')
    expect(session.ready.value).toBe(true)
    expect(session.log.value).toHaveLength(1)
  })

  it.each([
    ['manual mode', false, true],
    ['hands-free, the same card still in view', true, false],
  ])('only offers the copy: %s', async (_label, hands, fresh) => {
    handsFree.value = hands
    mountOn()
    await shoot([[clu, 40]], { fresh: true })
    expect(session.copyOffer.value).toBeNull()
    expect(await shoot([[clu, 40]], { fresh })).toBe('same')
    expect(session.target.quantity).toBe(3)
    expect(session.copyOffer.value).toEqual({ foil: false })

    session.addAnotherCopy()
    expect(session.target.quantity).toBe(4)
    expect(session.copyOffer.value).toBeNull()
    session.addAnotherCopy()
    expect(session.target.quantity).toBe(4)
  })

  it('still counts a fresh copy whose first scan never got an answer', async () => {
    handsFree.value = true
    mountOn()
    await shoot([[clu, 40]], { fresh: true })
    m.scan.mockRejectedValueOnce(new TypeError('Failed to fetch'))
    await session.handleCapture({
      fingerprints: [],
      printingFingerprints: [],
      setText: '',
      foil: false,
      fresh: true,
    })
    expect(await shoot([[clu, 40]], { fresh: false })).toBe('copy')
    expect(session.target.quantity).toBe(4)
  })
})

describe('useScanSession — a scan that finds no card', () => {
  it('hands every kind of hash of the capture to the scan', async () => {
    mountOn()
    m.scan.mockResolvedValueOnce({ data: [] })
    const [named, printing] = [[new Uint8Array(32)], [new Uint8Array(32).fill(1)]]
    await session.handleCapture({
      fingerprints: named,
      printingFingerprints: printing,
      setText: '',
      foil: false,
      fresh: true,
    })
    expect(m.scan).toHaveBeenLastCalledWith(
      expect.objectContaining({ fingerprints: named, printingFingerprints: printing }),
    )
  })

  it('says which failure it was, leaves the card alone, and clears on the next match', async () => {
    mountOn()
    await shoot([[clu, 40]])
    const fail = async (error: unknown) => {
      m.scan.mockRejectedValueOnce(error)
      return session.handleCapture({
        fingerprints: [],
        printingFingerprints: [],
        setText: '',
        foil: false,
        fresh: true,
      })
    }
    expect(await fail(new ApiError('no index', 404, 'scanner_unavailable'))).toBe('unmatched')
    expect(session.scanProblem.value).toBe('unavailable')
    await fail(new ApiError('slow down', 429))
    expect(session.scanProblem.value).toBe('rate_limited')
    await shoot([])
    expect(session.scanProblem.value).toBe('unrecognized')
    expect(session.match.value?.name).toBe('Lightning Bolt')
    expect(session.target.quantity).toBe(3)

    await shoot([[clu, 40]])
    expect(session.scanProblem.value).toBeNull()
  })
})

describe('useScanSession — an uncertain match', () => {
  const CLOSE: Ranked = [
    [clu, 60],
    [opt, 62],
  ]
  const auto = { auto: true, fresh: true }

  it('is flagged until the user picks, edits or confirms', async () => {
    mountOn()
    const acts = [
      () => session.pickCandidate(clu),
      () => session.selectId('m10'),
      () => session.setName('Opt'),
      () => session.adjust('quantity', 1),
      () => session.confirmCurrent(),
      () => session.discardCurrent(),
    ]
    for (const act of acts) {
      await shoot(CLOSE)
      expect(session.uncertain.value).toBe(true)
      await act()
      await flushPromises()
      expect(session.uncertain.value).toBe(false)
      session.discardCurrent()
      await flushPromises()
    }
  })

  it('is settled by a clear second read, and still commits on the next manual scan', async () => {
    mountOn()
    await shoot(CLOSE)
    await shoot([[clu, 40]])
    expect(session.uncertain.value).toBe(false)
    session.discardCurrent()
    await flushPromises()

    await shoot(CLOSE)
    await shoot([[opt, 30]], { fresh: true })
    expect(m.save).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({ id: 'clu' }))
  })

  it('hands-free, changes nothing while another look is possible', async () => {
    handsFree.value = true
    mountOn()
    expect(await shoot(CLOSE, { ...auto, canRetake: true })).toBe('unsure')
    expect(session.match.value).toBeNull()
    expect(session.scanProblem.value).toBeNull()
    expect(await shoot(CLOSE, { auto: true })).toBe('matched')
    expect(session.uncertain.value).toBe(true)
  })

  it.each([
    ['the same card', CLOSE, { foil: false }],
    ['another card', CLOSE.map(([c, d]) => [c, 122 - d] as [Card, number]).reverse(), null],
  ])(
    'hands-free, holds a doubtful read of %s behind the one on screen',
    async (_l, read, offer) => {
      handsFree.value = true
      mountOn()
      await shoot([[clu, 40]], auto)
      expect(await shoot(read, auto)).toBe('unsure')
      expect(session.scanProblem.value).toBe('uncertain')
      expect(session.copyOffer.value).toEqual(offer)
      expect(session.match.value?.name).toBe('Lightning Bolt')
      expect(session.target.quantity).toBe(3)
      expect(session.uncertain.value).toBe(false)
      expect(m.save).not.toHaveBeenCalled()

      await session.confirmCurrent()
      expect(m.save).toHaveBeenCalledOnce()
      expect(session.scanProblem.value).toBeNull()
    },
  )

  it('hands-free, the user can count the held read, once', async () => {
    handsFree.value = true
    mountOn()
    await shoot([[clu, 40]], auto)
    await shoot(CLOSE, auto)
    session.addAnotherCopy()
    expect(session.target.quantity).toBe(4)
    expect(session.scanProblem.value).toBeNull()
    // The card is still in view: a tap on it is no third copy.
    expect(await shoot([[clu, 40]])).toBe('same')
    expect(session.target.quantity).toBe(4)
  })

  it('hands-free, never counts a doubtful tap as a copy', async () => {
    handsFree.value = true
    mountOn()
    await shoot([[clu, 40]], auto)
    expect(await shoot(CLOSE, { fresh: true })).toBe('same')
    expect(session.target.quantity).toBe(3)
    expect(session.copyOffer.value).not.toBeNull()
  })

  it('hands-free, a clearer read of the same physical card replaces the doubtful one', async () => {
    handsFree.value = true
    mountOn()
    await shoot(CLOSE, auto)
    expect(await shoot([[opt, 30]], { fresh: false })).toBe('matched')
    expect(session.match.value?.name).toBe('Opt')
    expect(session.uncertain.value).toBe(false)
    expect(m.save).not.toHaveBeenCalled()
  })

  it('is still saved by Stop and leaving', async () => {
    handsFree.value = true
    mountOn()
    await shoot(CLOSE, auto)
    expect(await session.finalizeCurrent()).toBe(true)
    expect(m.save).toHaveBeenCalledOnce()
  })
})

describe('useScanSession — correcting a card after counting copies', () => {
  const counted = async () => {
    handsFree.value = true
    mountOn()
    await shoot([[clu, 40]], { fresh: true })
    await shoot([[clu, 40]], { fresh: true })
    await shoot([[clu, 40]], { fresh: true, foil: true })
    expect(session.target).toEqual({ quantity: 4, foil_quantity: 1 })
  }

  it.each([
    ['printing', () => session.selectId('m10')],
    ['candidate', () => session.pickCandidate(m10)],
    ['name', () => session.setName('Opt')],
    ['other card', () => session.pickCandidate(opt)],
    [
      'printing, twice at once',
      () => {
        session.selectId('m10')
        session.selectId('clu')
      },
    ],
  ])('keeps them and their finishes: %s', async (_label, correct) => {
    await counted()
    pick<Card[]>('printings').value = [m10, clu, opt]
    correct()
    await flushPromises()
    expect(session.target).toEqual({ quantity: 4, foil_quantity: 1 })
    expect(session.pendingCopies.value).toBe(3)
  })

  it('starts the next card from one copy', async () => {
    await counted()
    session.selectId('m10')
    session.discardCurrent()
    await flushPromises()
    await shoot([[clu, 40]], { fresh: true })
    expect(session.pendingCopies.value).toBe(1)
  })
})

describe('useScanSession — a card owed by a capture that was not taken in', () => {
  const DOUBT: Ranked = [
    [clu, 60],
    [opt, 62],
  ]
  const auto = { auto: true, fresh: true }
  async function holdBehind(read: Ranked = DOUBT) {
    handsFree.value = true
    mountOn()
    await shoot([[clu, 40]], auto)
    expect(await shoot(read, auto)).toBe('unsure')
    expect(session.readOwed.value).toBe(true)
  }

  it.each([
    ['printing', () => session.selectId('m10')],
    ['candidate', () => session.pickCandidate(m10)],
    ['name', () => session.setName('Opt')],
    ['fewer copies', () => session.adjust('quantity', -1)],
  ])('is still owed, and said so, after correcting the one on screen: %s', async (_l, act) => {
    await holdBehind()
    act()
    await flushPromises()
    expect(session.readOwed.value).toBe(true)
    expect(session.scanProblem.value).toBe('uncertain')
  })

  it('is still owed after one more copy of a different card', async () => {
    await holdBehind([
      [opt, 60],
      [clu, 62],
    ])
    session.adjust('quantity', 1)
    expect(session.readOwed.value).toBe(true)
    expect(session.scanProblem.value).toBe('uncertain')
  })

  it.each([
    ['Add another copy', () => session.addAnotherCopy()],
    ['the stepper', () => session.adjust('foil_quantity', 1)],
    ['a name pick', () => session.startNamedMatch('Lightning Bolt')],
    [
      'the quick-add box',
      () =>
        session.logManualEntry(
          { card: m10, quantity: 1, foil_quantity: 0, previous: { quantity: 0, foil_quantity: 0 } },
          'collection',
        ),
    ],
  ])('is settled when the user counts it: %s', async (_l, act) => {
    await holdBehind()
    await act()
    await flushPromises()
    expect(session.readOwed.value).toBe(false)
    expect(session.scanProblem.value).toBeNull()
  })

  it('counts as a copy when a tap then reads it clearly', async () => {
    await holdBehind()
    expect(await shoot([[clu, 40]], { fresh: false })).toBe('copy')
    expect(session.target.quantity).toBe(4)
    expect(session.readOwed.value).toBe(false)
  })

  it('is owed when a save refused it, but not when it was no new card', async () => {
    handsFree.value = true
    mountOn()
    await shoot([[clu, 40]], auto)
    m.save.mockRejectedValue(new TypeError('Failed to fetch'))
    expect(await shoot([[opt, 40]], { fresh: false })).toBe('refused')
    expect(session.readOwed.value).toBe(false)
    expect(await shoot([[opt, 40]], auto)).toBe('refused')
    expect(session.readOwed.value).toBe(true)
  })
})

describe('useScanSession — writing each physical card once', () => {
  const DOUBT: Ranked = [
    [clu, 60],
    [opt, 62],
  ]

  it.each([
    ['hands-free, another card replaced it', true, true],
    ['by hand, whatever the camera says', false, false],
  ])('saves an unchecked doubtful card before the next: %s', async (_l, hands, fresh) => {
    handsFree.value = hands
    mountOn()
    await shoot(DOUBT, { fresh: true })
    expect(session.uncertain.value).toBe(true)
    expect(await shoot([[opt, 30]], { fresh })).toBe('matched')
    expect(m.save).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({ id: 'clu' }))
  })

  it('does not move a written copy to another printing on a better read', async () => {
    mountOn()
    await shoot([[clu, 40]])
    await session.commitCurrent()
    await shoot([[clu, 40]], { setText: '146/249 R M10 EN' })
    expect(session.selectedId.value).toBe('clu')
    await session.finalizeCurrent()
    expect(m.save).toHaveBeenCalledOnce()
  })

  it('lets a save started while the scan was out land before acting on the answer', async () => {
    mountOn()
    await shoot([[clu, 40]])
    let answer!: (value: unknown) => void
    let saved!: () => void
    m.scan.mockReturnValueOnce(new Promise((resolve) => (answer = resolve)))
    m.save.mockReturnValueOnce(new Promise((resolve) => (saved = resolve)))
    const capturing = session.handleCapture({
      fingerprints: [],
      printingFingerprints: [],
      setText: '146/249 R M10 EN',
      foil: false,
      fresh: false,
    })
    const leaving = session.finalizeCurrent()
    answer({ data: [{ card: clu, distance: 40, face_index: 0 }] })
    await flushPromises()
    saved()
    await Promise.all([capturing, leaving])
    await flushPromises()
    expect(session.selectedId.value).toBe('clu')
    await session.finalizeCurrent()
    expect(m.save).toHaveBeenCalledOnce()
  })
})

describe('useScanSession — another artwork that pushed the one on screen off the list', () => {
  // A full answer whose far end is well behind the winner: `clu` is not in it.
  const crowded: Ranked = [
    [m10, 20],
    ...Array.from({ length: 24 }, (_, i): [Card, number] => [
      makeCard(`far${i}`, { name: `Far ${i}` }),
      60 + i,
    ]),
  ]

  it('is its own card when an earlier scan had listed that printing', async () => {
    handsFree.value = true
    mountOn()
    await shoot([[clu, 20]], { fresh: true })
    expect(await shoot(crowded, { fresh: true })).toBe('matched')
    expect(m.save).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({ id: 'clu' }))
    expect(session.selectedId.value).toBe('m10')
  })

  it('is another copy when the server may not know that printing at all', async () => {
    handsFree.value = true
    mountOn()
    await shoot([[bolt('unloaded', 'xyz', '9'), 20]], { fresh: true })
    session.selectId('clu')
    await flushPromises()
    expect(await shoot(crowded, { fresh: true })).toBe('copy')
  })
})
