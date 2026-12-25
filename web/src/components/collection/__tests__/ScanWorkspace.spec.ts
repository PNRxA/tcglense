import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { enableAutoUnmount, flushPromises, shallowMount } from '@vue/test-utils'
import type { Ref } from 'vue'
import { createPinia, setActivePinia } from 'pinia'
import ScanWorkspace from '@/components/collection/ScanWorkspace.vue'
import ScanAssistantTip from '@/components/collection/ScanAssistantTip.vue'
import ScanCameraSurface from '@/components/collection/ScanCameraSurface.vue'
import ScanCaptureDock from '@/components/collection/ScanCaptureDock.vue'
import ScanMatchPanel from '@/components/collection/ScanMatchPanel.vue'
import QuickAddBox from '@/components/collection/QuickAddBox.vue'
import { useScanPreferencesStore } from '@/stores/scanPreferences'

// Typed mock helpers (the repo's lint requires a type parameter on vi.fn()).
const voidFn = () => vi.fn<() => void>()

// The scanner + session composables are mocked to controllable refs so the test drives the
// auto-scroll decision directly, without a real camera / OpenCV / network. Each field ScanWorkspace
// reads is a shared ref exposed on `scanner` / `session` so a test can mutate `.value`.
const H = vi.hoisted(() => ({
  scanner: {} as Record<string, unknown>,
  session: {} as Record<string, unknown>,
  capture: vi.fn<(...args: unknown[]) => Promise<unknown>>(),
  release: vi.fn<() => void>(),
  toggleTorch: vi.fn<() => Promise<void>>(),
  addAnotherCopy: vi.fn<() => void>(),
  leaveGuard: null as null | (() => Promise<boolean>),
  handleCapture: vi.fn<(...args: unknown[]) => Promise<string>>(),
  confirmCurrent: vi.fn<() => Promise<void>>(),
  logManualEntry: vi.fn<(add: unknown, surface: unknown) => void>(),
  discardCurrent: vi.fn<() => void>(),
  finalizeCurrent: vi.fn<() => Promise<boolean>>(),
  switchDestination: vi.fn<(key: unknown) => Promise<boolean>>(),
  startNamedMatch: vi.fn<(name: string) => Promise<boolean>>(),
  choice: {} as Record<string, unknown>,
  mcp: { value: false },
}))

vi.mock('@/composables/usePublicConfig', () => ({ useMcpEnabled: () => H.mcp }))

vi.mock('vue-router', () => ({
  onBeforeRouteLeave: (guard: () => Promise<boolean>) => {
    H.leaveGuard = guard
  },
}))

vi.mock('@/composables/useCardScanner', async () => {
  const { ref } = await import('vue')
  H.scanner.status = ref('ready')
  H.scanner.errorMessage = ref(null)
  H.scanner.ocrLoading = ref(false)
  H.scanner.cvStatus = ref('ready')
  H.scanner.interrupted = ref(false)
  H.scanner.autoReady = ref(false)
  H.scanner.capturedInView = ref(false)
  H.scanner.torchSupported = ref(false)
  H.scanner.torchOn = ref(false)
  H.scanner.detectedQuad = ref({
    a: { x: 0, y: 0 },
    b: { x: 1, y: 0 },
    c: { x: 1, y: 1 },
    d: { x: 0, y: 1 },
  })
  return {
    useCardScanner: () => ({
      ...H.scanner,
      start: voidFn(),
      stop: voidFn(),
      switchCamera: voidFn(),
      toggleTorch: H.toggleTorch,
      capture: H.capture,
      release: H.release,
    }),
  }
})

vi.mock('@/composables/useScanSession', async () => {
  const { ref } = await import('vue')
  const s = H.session
  s.match = ref(null)
  s.prints = ref([])
  s.printsFilter = ref('')
  s.printsFiltered = ref([])
  s.printsLoading = ref(false)
  s.printsLoadingMore = ref(false)
  s.printsError = ref(false)
  s.printsTotal = ref(0)
  s.printsHasMore = ref(false)
  s.selectedId = ref('')
  s.selectedCard = ref(null)
  s.owned = ref({ quantity: 0, foil_quantity: 0 })
  s.target = ref({ quantity: 0, foil_quantity: 0 })
  s.ready = ref(false)
  s.advanceReady = ref(true)
  s.resolving = ref(false)
  s.finalizing = ref(false)
  s.undoing = ref(false)
  s.ownedError = ref(false)
  s.candidates = ref([])
  s.log = ref([])
  s.addedCount = ref(0)
  s.scanProblem = ref(null)
  s.copyOffer = ref(null)
  s.uncertain = ref(false)
  s.readOwed = ref(false)
  s.pendingCopies = ref(0)
  s.commitError = ref(false)
  s.commitProblem = ref(null)
  s.undoProblems = ref([])
  s.destinationNotice = ref(null)
  s.destination = ref({ kind: 'collection' })
  s.destinationInfo = ref({
    key: { kind: 'collection' },
    name: 'Collection',
    phrase: 'your collection',
  })
  s.destinationBinder = ref(undefined)
  s.destinationDeck = ref(undefined)
  s.deckSection = ref('auto')
  s.addToCollection = ref(false)
  s.countMode = ref('absolute')
  return {
    useScanSession: () => ({
      ...s,
      handleCapture: H.handleCapture,
      finalizeCurrent: H.finalizeCurrent,
      confirmCurrent: H.confirmCurrent,
      discardCurrent: H.discardCurrent,
      selectId: voidFn(),
      setName: voidFn(),
      adjust: voidFn(),
      addAnotherCopy: H.addAnotherCopy,
      undo: voidFn(),
      logManualEntry: H.logManualEntry,
      retryOwned: voidFn(),
      retryPrintings: voidFn(),
      pickCandidate: voidFn(),
      loadMorePrintings: voidFn(),
      switchDestination: H.switchDestination,
      approveCollectionAdd: voidFn(),
      declineCollectionAdd: voidFn(),
      startNamedMatch: H.startNamedMatch,
    }),
  }
})

vi.mock('@/composables/scan/useScanDestinationChoice', async () => {
  const { ref } = await import('vue')
  H.choice.key = ref({ kind: 'collection' })
  H.choice.binders = ref([])
  H.choice.decks = ref([])
  H.choice.invalid = ref(false)
  H.choice.loading = ref(false)
  return { useScanDestinationChoice: () => H.choice }
})

// The session's current match, so a test can put a card on screen and let the mocked
// confirm/discard clear it the way the real session does.
const matchRef = () => H.session.match as Ref<unknown>
const A_MATCH = { ocrName: 'Sol Ring', hint: {}, candidates: ['Sol Ring'], name: 'Sol Ring' }

// jsdom implements neither of these; stub them so reviewMatch() can call them and be asserted.
const scrollIntoView = vi.fn<() => void>()
const focus = vi.fn<() => void>()
let isDesktop = false

beforeEach(() => {
  // The scan preferences are persisted, so a test that flips the toggle would otherwise
  // leak that setting into every test after it.
  localStorage.clear()
  setActivePinia(createPinia())
  isDesktop = false
  scrollIntoView.mockClear()
  focus.mockClear()
  H.capture.mockReset()
  H.capture.mockResolvedValue({ fingerprints: [1], setText: '', foil: false, fresh: true })
  H.handleCapture.mockReset()
  H.handleCapture.mockResolvedValue('matched')
  matchRef().value = null
  // The real confirm/discard clear the panel; a failed save is the override a test sets.
  H.confirmCurrent.mockReset()
  H.confirmCurrent.mockImplementation(async () => {
    matchRef().value = null
  })
  H.discardCurrent.mockReset()
  H.discardCurrent.mockImplementation(() => {
    matchRef().value = null
  })
  H.finalizeCurrent.mockReset()
  H.finalizeCurrent.mockResolvedValue(true)
  Object.defineProperty(document, 'visibilityState', { configurable: true, value: 'visible' })
  Element.prototype.scrollIntoView = scrollIntoView
  HTMLElement.prototype.focus = focus
  window.matchMedia = vi.fn<(query: string) => MediaQueryList>().mockImplementation(
    (query: string) =>
      ({
        matches: query.includes('min-width: 1024px') ? isDesktop : false,
        media: query,
        onchange: null,
        addEventListener: voidFn(),
        removeEventListener: voidFn(),
        addListener: voidFn(),
        removeListener: voidFn(),
        dispatchEvent: vi.fn<() => boolean>(),
      }) as unknown as MediaQueryList,
  )
})

// The view now listens on `document`/`window` (see onPageHidden), so a wrapper left mounted
// would keep reacting to the next test's events.
enableAutoUnmount(afterEach)

afterEach(() => {
  vi.clearAllMocks()
})

async function mountAndCapture() {
  const wrapper = shallowMount(ScanWorkspace)
  await wrapper.findComponent(ScanCameraSurface).vm.$emit('capture')
  await flushPromises()
  return wrapper
}

describe('ScanWorkspace auto-scroll to review', () => {
  it('scrolls the review into view after a fresh match, without stealing focus (default on)', async () => {
    await mountAndCapture()
    expect(H.handleCapture).toHaveBeenCalledOnce()
    expect(scrollIntoView).toHaveBeenCalledExactlyOnceWith(
      expect.objectContaining({ block: 'start' }),
    )
    // The automatic scroll must not move keyboard focus (only the manual "Review" tap does).
    expect(focus).not.toHaveBeenCalled()
  })

  it('does not scroll when the toggle is off', async () => {
    useScanPreferencesStore().setAutoScrollToReview(false)
    await mountAndCapture()
    expect(H.handleCapture).toHaveBeenCalledOnce()
    expect(scrollIntoView).not.toHaveBeenCalled()
  })

  it('does not scroll on the two-column (lg+) layout, where the review is already visible', async () => {
    isDesktop = true
    await mountAndCapture()
    expect(H.handleCapture).toHaveBeenCalledOnce()
    expect(scrollIntoView).not.toHaveBeenCalled()
  })

  it('does not scroll when the capture was not a fresh match (same / unmatched / busy)', async () => {
    H.handleCapture.mockResolvedValue('same')
    await mountAndCapture()
    expect(H.handleCapture).toHaveBeenCalledOnce()
    expect(scrollIntoView).not.toHaveBeenCalled()
  })

  it('the manual Review control scrolls and does move focus', async () => {
    const wrapper = shallowMount(ScanWorkspace)
    await wrapper.findComponent(ScanCaptureDock).vm.$emit('review')
    await flushPromises()
    expect(scrollIntoView).toHaveBeenCalledOnce()
    expect(focus).toHaveBeenCalledOnce()
  })
})

describe('ScanWorkspace hands-free', () => {
  const autoReady = () => H.scanner.autoReady as Ref<boolean>

  beforeEach(() => {
    autoReady().value = false
  })

  it('captures a steady card by itself and leaves the camera on screen', async () => {
    useScanPreferencesStore().setHandsFree(true)
    shallowMount(ScanWorkspace)
    expect(H.capture).not.toHaveBeenCalled()

    autoReady().value = true
    await flushPromises()
    expect(H.capture).toHaveBeenCalledOnce()
    expect(H.handleCapture).toHaveBeenCalledOnce()
    expect(scrollIntoView).not.toHaveBeenCalled()
  })

  it('does nothing by itself while the preference is off (the default)', async () => {
    shallowMount(ScanWorkspace)
    autoReady().value = true
    await flushPromises()
    expect(H.capture).not.toHaveBeenCalled()
  })

  it.each([
    ['commitProblem', { code: 'not_in_collection', message: 'uncovered' }],
    ['ownedError', true],
    ['scanProblem', 'unavailable'],
    ['scanProblem', 'uncertain'],
    ['uncertain', true],
  ])('waits for the user while %s needs them', async (field, value) => {
    const state = H.session[field] as Ref<unknown>
    const before = state.value
    matchRef().value = A_MATCH
    state.value = value
    useScanPreferencesStore().setHandsFree(true)
    shallowMount(ScanWorkspace)
    autoReady().value = true
    await flushPromises()
    expect(H.capture).not.toHaveBeenCalled()

    state.value = before
    await flushPromises()
    expect(H.capture).toHaveBeenCalledOnce()
  })

  it.each([
    ['the second look when the card stayed put', false],
    ['the first read when it moved on', true],
  ])('looks once more at a doubtful card, and uses %s', async (_label, movedOn) => {
    const first = { fingerprints: [1], setText: '', foil: false, fresh: true }
    const second = { ...first, fingerprints: [2], fresh: false }
    // The camera answers null, and leaves the new card uncaptured, when another one is there.
    H.capture.mockResolvedValueOnce(first).mockResolvedValueOnce(movedOn ? null : second)
    H.handleCapture.mockResolvedValue('unsure')
    useScanPreferencesStore().setHandsFree(true)
    shallowMount(ScanWorkspace)
    autoReady().value = true
    await flushPromises()
    expect(H.capture.mock.calls).toEqual([[], [{ sameCardOnly: true }]])
    expect(H.handleCapture.mock.calls).toEqual([
      [first, { auto: true, canRetake: true }],
      [movedOn ? first : second, { auto: true }],
    ])
  })

  describe('with a doubtful card held behind the one on screen', () => {
    const inView = () => H.scanner.capturedInView as Ref<boolean>
    const owed = () => H.session.readOwed as Ref<boolean>

    async function hold() {
      matchRef().value = A_MATCH
      H.handleCapture.mockImplementation(async () => {
        inView().value = true
        owed().value = true
        return 'unsure'
      })
      useScanPreferencesStore().setHandsFree(true)
      const wrapper = shallowMount(ScanWorkspace)
      autoReady().value = true
      await flushPromises()
      autoReady().value = false
      await flushPromises()
      return wrapper
    }

    afterEach(() => {
      inView().value = false
      owed().value = false
    })

    it('gives it back to the camera when the panel clears, whatever the outline does', async () => {
      const wrapper = await hold()
      const quad = H.scanner.detectedQuad as Ref<unknown>
      const before = quad.value
      quad.value = null
      await flushPromises()
      quad.value = before
      await wrapper.findComponent(ScanMatchPanel).vm.$emit('confirm')
      await flushPromises()
      expect(H.release).toHaveBeenCalledOnce()
    })

    it('leaves it to the user once they scan it by hand', async () => {
      const wrapper = await hold()
      H.handleCapture.mockResolvedValue('same')
      await wrapper.findComponent(ScanCaptureDock).vm.$emit('capture')
      await flushPromises()
      matchRef().value = null
      await flushPromises()
      expect(H.release).not.toHaveBeenCalled()
    })
  })

  it('is not stopped by an old failure with no card on screen', async () => {
    const problem = H.session.commitProblem as Ref<unknown>
    problem.value = { code: 'failed', message: "Couldn't undo that change." }
    useScanPreferencesStore().setHandsFree(true)
    shallowMount(ScanWorkspace)
    autoReady().value = true
    await flushPromises()
    expect(H.capture).toHaveBeenCalledOnce()
    problem.value = null
  })

  it('stops waiting for a capture that never settles, so a link still works', async () => {
    vi.useFakeTimers()
    try {
      H.capture.mockReturnValue(new Promise(() => {}))
      useScanPreferencesStore().setHandsFree(true)
      shallowMount(ScanWorkspace)
      autoReady().value = true
      await vi.advanceTimersByTimeAsync(0)
      let left = false
      void H.leaveGuard!().then(() => (left = true))
      await vi.advanceTimersByTimeAsync(4_000)
      expect(left).toBe(false)
      await vi.advanceTimersByTimeAsync(1_500)
      expect(left).toBe(true)
      expect(H.finalizeCurrent).toHaveBeenCalled()
    } finally {
      vi.useRealTimers()
    }
  })

  it('lets a capture in flight finish before leaving, then saves its card', async () => {
    let finish!: (value: unknown) => void
    H.capture.mockReturnValue(new Promise((resolve) => (finish = resolve)))
    useScanPreferencesStore().setHandsFree(true)
    shallowMount(ScanWorkspace)
    autoReady().value = true
    await flushPromises()

    const leaving = H.leaveGuard!()
    await flushPromises()
    expect(H.finalizeCurrent).not.toHaveBeenCalled()
    finish({ fingerprints: [], setText: '', foil: false, fresh: true })
    await expect(leaving).resolves.toBe(true)
    expect(H.finalizeCurrent).toHaveBeenCalledOnce()
  })
})

describe('ScanWorkspace assistant tip', () => {
  const status = () => H.scanner.status as Ref<string>
  beforeEach(() => {
    H.mcp.value = true
    status().value = 'idle'
  })
  afterEach(() => {
    H.mcp.value = false
    status().value = 'ready'
  })
  const shows = async (wrapper: ReturnType<typeof shallowMount>) => {
    await flushPromises()
    return wrapper.findComponent(ScanAssistantTip).exists()
  }

  it('shows only while no camera is running and nothing is under review', async () => {
    const wrapper = shallowMount(ScanWorkspace)
    expect(await shows(wrapper)).toBe(true)
    for (const running of ['starting', 'ready']) {
      status().value = running
      expect(await shows(wrapper), `${running}`).toBe(false)
    }
    status().value = 'denied'
    expect(await shows(wrapper)).toBe(true)
    matchRef().value = A_MATCH
    expect(await shows(wrapper)).toBe(false)
  })

  it('is the last block on the page, so it never moves the camera or the review', () => {
    const wrapper = shallowMount(ScanWorkspace)
    const results = wrapper.find('section[aria-label="Scan results"]').element
    expect(results.lastElementChild).toBe(wrapper.findComponent(ScanAssistantTip).element)
  })

  it('stays away with MCP off, and once hidden on this device', async () => {
    H.mcp.value = false
    expect(await shows(shallowMount(ScanWorkspace))).toBe(false)
    H.mcp.value = true
    const wrapper = shallowMount(ScanWorkspace)
    useScanPreferencesStore().dismissAssistantTip()
    expect(await shows(wrapper)).toBe(false)
    setActivePinia(createPinia())
    expect(await shows(shallowMount(ScanWorkspace))).toBe(false)
  })
})

describe('ScanWorkspace controls', () => {
  it('passes the torch and the copy offer through', async () => {
    const offer = H.session.copyOffer as Ref<unknown>
    offer.value = { foil: false }
    const wrapper = shallowMount(ScanWorkspace)
    const dock = wrapper.findComponent(ScanCaptureDock)
    expect(dock.props('copyOffer')).toEqual({ foil: false })
    await dock.vm.$emit('addCopy')
    expect(H.addAnotherCopy).toHaveBeenCalledOnce()
    await wrapper.findComponent(ScanCameraSurface).vm.$emit('toggleTorch')
    expect(H.toggleTorch).toHaveBeenCalledOnce()
    offer.value = null
  })
})

describe('ScanWorkspace add-by-name fallback', () => {
  function setDestination(info: { key: { kind: string }; name: string; phrase: string }) {
    ;(H.session.destination as Ref<unknown>).value = info.key
    ;(H.session.destinationInfo as Ref<unknown>).value = info
  }

  afterEach(() =>
    setDestination({ key: { kind: 'collection' }, name: 'Collection', phrase: 'your collection' }),
  )

  it('writes to the wish list through the box when the wish list is the destination', () => {
    setDestination({ key: { kind: 'wishlist' }, name: 'Wish list', phrase: 'your wish list' })
    const wrapper = shallowMount(ScanWorkspace)
    const box = wrapper.findComponent(QuickAddBox)
    expect(box.props('list')).toBe('wishlist')
    expect(box.props('pickOnly')).toBe(false)
  })

  it('routes a by-name pick into a tentative match for a binder, never a collection write', async () => {
    H.startNamedMatch.mockResolvedValue(true)
    setDestination({
      key: { kind: 'binder', binderId: 4, gapsOnly: false } as { kind: string },
      name: 'Trade binder',
      phrase: 'Trade binder',
    })
    const wrapper = shallowMount(ScanWorkspace)
    const box = wrapper.findComponent(QuickAddBox)
    expect(box.props('pickOnly')).toBe(true)
    expect(box.props('targetLabel')).toBe('Trade binder')
    // The box asks before clearing its term: the session can refuse a pick while busy.
    const accept = box.props('acceptPick') as (name: string) => Promise<boolean>
    expect(await accept('Sol Ring')).toBe(true)
    await flushPromises()
    expect(H.startNamedMatch).toHaveBeenCalledExactlyOnceWith('Sol Ring')
    expect(H.logManualEntry).not.toHaveBeenCalled()

    // A busy session's refusal reaches the box, which then keeps what the user typed.
    H.startNamedMatch.mockResolvedValueOnce(false)
    expect(await accept('Sol Ring')).toBe(false)
  })

  it('names the destination in the page copy instead of the collection', () => {
    setDestination({ key: { kind: 'deck' }, name: 'Atraxa', phrase: 'Atraxa' })
    const wrapper = shallowMount(ScanWorkspace)
    expect(wrapper.find('header').text()).toContain('adds the previous one to Atraxa')
    expect(wrapper.find('header').text()).not.toContain('collection')
  })

  it('files a card added by name in the same session history', async () => {
    // The fallback box writes to the same collection the scanner does. Before this, a card
    // added by name left the tally reading one short and was the one add in the session with
    // no one-tap undo.
    const wrapper = shallowMount(ScanWorkspace)
    const write = {
      id: 'sol-ring',
      quantity: 1,
      foil_quantity: 0,
      previous: { quantity: 0, foil_quantity: 0 },
      card: { id: 'sol-ring', name: 'Sol Ring' },
    }
    // Through the callback prop (a save can land after a destination change unmounted the
    // box, which drops an emit), with the list the box wrote to.
    const report = wrapper.findComponent(QuickAddBox).props('reportSaved') as (
      w: unknown,
      list: string,
    ) => void
    report(write, 'collection')
    expect(H.logManualEntry).toHaveBeenCalledExactlyOnceWith(write, 'collection')
  })
})

describe('ScanWorkspace leaving the page', () => {
  /** jsdom's visibilityState is read-only, so drive it through the prototype like the browser. */
  function hidePage() {
    Object.defineProperty(document, 'visibilityState', { configurable: true, value: 'hidden' })
    document.dispatchEvent(new Event('visibilitychange'))
  }

  it('saves the tentative card and clears the panel when the page is hidden', async () => {
    matchRef().value = A_MATCH
    shallowMount(ScanWorkspace)

    hidePage()
    await flushPromises()

    // A backgrounded mobile tab can be discarded without ever unmounting, so hiding is the
    // last moment the card on screen can be written at all.
    expect(H.finalizeCurrent).toHaveBeenCalledOnce()
    expect(H.discardCurrent).toHaveBeenCalledOnce()
  })

  it('clears only the card it saved, never one a capture swapped in mid-save', async () => {
    // The one path that can finalize with a capture in flight: the user taps Scan and leaves
    // before the match request answers. That capture's handleCapture commits the settled card
    // and puts a NEW match on screen while this save settles — clearing "whatever is there
    // now" would silently drop a card that was scanned but never written.
    const nextMatch = { ...A_MATCH, name: 'Llanowar Elves' }
    matchRef().value = A_MATCH
    H.finalizeCurrent.mockImplementation(async () => {
      matchRef().value = nextMatch
      return true
    })
    shallowMount(ScanWorkspace)

    hidePage()
    await flushPromises()

    expect(H.discardCurrent).not.toHaveBeenCalled()
    expect(matchRef().value).toStrictEqual(nextMatch)
  })

  it('keeps the match on screen when that save failed, so it can be retried', async () => {
    H.finalizeCurrent.mockResolvedValue(false)
    matchRef().value = A_MATCH
    shallowMount(ScanWorkspace)

    hidePage()
    await flushPromises()

    expect(H.finalizeCurrent).toHaveBeenCalledOnce()
    expect(H.discardCurrent).not.toHaveBeenCalled()
    expect(matchRef().value).toStrictEqual(A_MATCH)
  })
})

describe('ScanWorkspace scroll back to the camera', () => {
  async function mountWithMatch(event: 'confirm' | 'discard') {
    matchRef().value = A_MATCH
    const wrapper = shallowMount(ScanWorkspace)
    await wrapper.findComponent(ScanMatchPanel).vm.$emit(event)
    await flushPromises()
    return wrapper
  }

  it('scrolls back after Add card, without stealing focus', async () => {
    await mountWithMatch('confirm')
    expect(H.confirmCurrent).toHaveBeenCalledOnce()
    expect(scrollIntoView).toHaveBeenCalledExactlyOnceWith(
      expect.objectContaining({ block: 'start' }),
    )
    expect(focus).not.toHaveBeenCalled()
  })

  it('scrolls back after Discard', async () => {
    await mountWithMatch('discard')
    expect(H.discardCurrent).toHaveBeenCalledOnce()
    expect(scrollIntoView).toHaveBeenCalledOnce()
  })

  it('stays put when the save failed and the match is still on screen to retry', async () => {
    H.confirmCurrent.mockImplementation(async () => {})
    await mountWithMatch('confirm')
    expect(H.confirmCurrent).toHaveBeenCalledOnce()
    expect(scrollIntoView).not.toHaveBeenCalled()
  })

  it('does not scroll on the two-column (lg+) layout, where the camera is already visible', async () => {
    isDesktop = true
    await mountWithMatch('confirm')
    expect(scrollIntoView).not.toHaveBeenCalled()
  })

  it('does not scroll when the toggle is off', async () => {
    useScanPreferencesStore().setAutoScrollToReview(false)
    await mountWithMatch('confirm')
    expect(scrollIntoView).not.toHaveBeenCalled()
  })
})
