import { beforeEach, describe, expect, it, vi } from 'vitest'
import { computed, defineComponent, h, ref } from 'vue'
import { mount } from '@vue/test-utils'
import { ApiError, type BinderDetail } from '@/lib/api'
import { useBinderArrange } from '@/composables/useBinderArrange'

// Rearranging: selection (toggle, Shift-click runs, the page on show), the landing spots of a
// shift and a block move, each op's intent as sent (never a layout), the confirmations, the
// notices from the answer's counts, the server's message on a refusal, turning to where a
// block landed, and Escape backing out one step at a time.

const mocks = vi.hoisted(() => ({
  arrange: vi.fn<(vars: unknown) => Promise<unknown>>(),
  replace: vi.fn<(to: unknown) => void>(),
}))

vi.mock('vue-router', () => ({
  useRoute: () => ({ query: { tab: 'x' } }),
  useRouter: () => ({ replace: mocks.replace }),
}))
vi.mock('@/composables/binderQueries', async () => {
  const { ref } = await import('vue')
  return {
    useArrangeBinderMutation: () => ({ mutateAsync: mocks.arrange, isPending: ref(false) }),
  }
})

/** A 3 × 3 binder: cards at 0, 1, 4 and 12, a gap at 6. */
function binder(): BinderDetail {
  const slot = (position: number) => ({ position }) as BinderDetail['slots'][number]
  return {
    id: 4,
    rows: 3,
    cols: 3,
    cover_slots: 0,
    linked: true,
    slots: [0, 1, 4, 12].map(slot),
    reserved: [{ position: 6 }] as BinderDetail['reserved'],
  } as BinderDetail
}

function setup(onStart = vi.fn<() => void>()) {
  let arrange!: ReturnType<typeof useBinderArrange>
  mount(
    defineComponent({
      setup() {
        arrange = useBinderArrange(
          computed(() => 'mtg'),
          ref(binder()),
          { onStart },
        )
        return () => h('div')
      },
    }),
    { attachTo: document.body },
  )
  return arrange
}

function answer(over: Partial<{ moved: number; removed: number; cleared: number }> = {}) {
  return { moved: 0, removed: 0, cleared: 0, binder: binder(), ...over }
}

function escape() {
  window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }))
}

beforeEach(() => {
  mocks.arrange.mockReset()
  mocks.replace.mockReset()
  document.body.replaceChildren()
})

describe('rearrange mode selection', () => {
  it('entering ends a single-card move; a click toggles, Shift-click adds a run', () => {
    const onStart = vi.fn<() => void>()
    const arrange = setup(onStart)
    arrange.toggle(3)
    expect(arrange.selection.value).toEqual([]) // not in the mode yet
    arrange.toggleMode()
    expect(onStart).toHaveBeenCalledTimes(1)
    arrange.toggle(3)
    arrange.toggle(14, true)
    expect(arrange.selection.value).toEqual([3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14])
    expect(arrange.summary.value).toEqual({ cards: 2, gaps: 1, empty: 9 })
    arrange.toggle(14)
    expect(arrange.selection.value).not.toContain(14)
  })

  it('"Select page" adds the pockets on show, then takes them away', () => {
    const arrange = setup()
    arrange.enter()
    arrange.selectPage([0, 1, 2])
    expect(arrange.selection.value).toEqual([0, 1, 2])
    arrange.selectPage([0, 1, 2])
    expect(arrange.selection.value).toEqual([])
  })

  it('Escape cancels the target first, then leaves the mode', () => {
    const arrange = setup()
    arrange.enter()
    arrange.toggle(0)
    arrange.startBlockMove()
    expect(arrange.target.value).toEqual({ kind: 'block' })
    escape()
    expect(arrange.target.value).toBeNull()
    expect(arrange.active.value).toBe(true)
    expect(arrange.selection.value).toEqual([0])
    escape()
    expect(arrange.active.value).toBe(false)
    expect(arrange.selection.value).toEqual([])
  })

  it('a click while picking a target never changes the selection', () => {
    const arrange = setup()
    arrange.enter()
    arrange.toggle(0)
    arrange.startBlockMove()
    arrange.toggle(5)
    expect(arrange.selection.value).toEqual([0])
  })

  it('counts the empty pockets "Close empty pockets" would close', () => {
    // Cards 0, 1, 4, 12 and the gap at 6: 2, 3, 5, 7–11 are holes.
    expect(setup().emptyCount.value).toBe(8)
  })
})

describe('block move', () => {
  it('sends the selection and the landing spot, then turns to where it landed', async () => {
    mocks.arrange.mockResolvedValue(answer({ moved: 5 }))
    const arrange = setup()
    arrange.enter()
    arrange.toggle(4)
    arrange.toggle(0)
    arrange.startBlockMove()
    expect(arrange.landingAt(20)?.label).toBe('Insert here')
    expect(arrange.landingAt(-1)).toBeNull()
    await arrange.land(20)
    expect(mocks.arrange).toHaveBeenCalledWith({
      game: 'mtg',
      binderId: 4,
      body: { op: 'move', positions: [0, 4], to: 20 },
    })
    expect(arrange.notice.value).toBe('Moved 5 cards and gaps.')
    expect(arrange.selection.value).toEqual([])
    expect(arrange.target.value).toBeNull()
    // Slot 21 is on page 3 (9 a page).
    expect(mocks.replace).toHaveBeenCalledWith({ query: { tab: 'x', page: '3' } })
  })

  it("keeps the selection and shows the server's message on a refusal", async () => {
    mocks.arrange.mockRejectedValue(new ApiError('Slot 1080 is past the binder.', 422))
    const arrange = setup()
    arrange.enter()
    arrange.toggle(0)
    arrange.startBlockMove()
    await arrange.land(3)
    expect(arrange.error.value).toBe('Slot 1080 is past the binder.')
    expect(arrange.selection.value).toEqual([0])
    expect(mocks.replace).not.toHaveBeenCalled()
  })
})

describe('shift from here', () => {
  it('offers only valid targets and sends the shift', async () => {
    mocks.arrange.mockResolvedValue(answer({ moved: 2 }))
    const onStart = vi.fn<() => void>()
    const arrange = setup(onStart)
    arrange.startShift(4)
    expect(onStart).toHaveBeenCalled()
    expect(arrange.landingAt(2)?.label).toBe('Shift here') // 2, 3 empty
    expect(arrange.landingAt(1)).toBeNull() // a card at 1
    expect(arrange.landingAt(4)).toBeNull()
    await arrange.land(1)
    expect(mocks.arrange).not.toHaveBeenCalled()
    await arrange.land(7)
    expect(mocks.arrange).toHaveBeenCalledWith({
      game: 'mtg',
      binderId: 4,
      body: { op: 'shift', from: 4, to: 7 },
    })
    expect(arrange.notice.value).toBe('Shifted 2 cards and gaps.')
  })

  it("shows the server's refusal", async () => {
    mocks.arrange.mockRejectedValue(new ApiError('Slot 3 is in the way.', 409))
    const arrange = setup()
    arrange.startShift(4)
    await arrange.land(2)
    expect(arrange.error.value).toBe('Slot 3 is in the way.')
  })

  it('never starts from the cover', () => {
    const arrange = setup()
    arrange.startShift(-1)
    expect(arrange.target.value).toBeNull()
  })
})

describe('single-pocket shortcuts', () => {
  it('"Add an empty pocket here" shifts by one', async () => {
    mocks.arrange.mockResolvedValue(answer({ moved: 3 }))
    const arrange = setup()
    await arrange.insertPocketAt(4)
    expect(mocks.arrange).toHaveBeenCalledWith({
      game: 'mtg',
      binderId: 4,
      body: { op: 'shift', from: 4, to: 5 },
    })
    expect(arrange.notice.value).toBe('Added an empty pocket at slot 5.')
  })

  it('"Remove and close up" removes the one pocket with close-up', async () => {
    mocks.arrange.mockResolvedValue(answer({ moved: 2, removed: 1 }))
    const arrange = setup()
    await arrange.closeUpAt(4)
    expect(mocks.arrange).toHaveBeenCalledWith({
      game: 'mtg',
      binderId: 4,
      body: { op: 'remove', positions: [4], close_up: true },
    })
    expect(arrange.notice.value).toBe('Removed 1 card, closed up 1 pocket.')
  })
})

describe('removal and compaction', () => {
  it('removes one card without asking', async () => {
    mocks.arrange.mockResolvedValue(answer({ removed: 1 }))
    const arrange = setup()
    arrange.enter()
    arrange.toggle(4)
    arrange.toggle(5)
    arrange.requestRemove(false)
    expect(arrange.confirm.value).toBeNull()
    await vi.waitFor(() => expect(mocks.arrange).toHaveBeenCalled())
    expect(mocks.arrange).toHaveBeenCalledWith({
      game: 'mtg',
      binderId: 4,
      body: { op: 'remove', positions: [4, 5], close_up: false },
    })
    await vi.waitFor(() => expect(arrange.selection.value).toEqual([]))
  })

  it('asks before removing more than one card, then closes up', async () => {
    mocks.arrange.mockResolvedValue(answer({ removed: 2, cleared: 1, moved: 1 }))
    const arrange = setup()
    arrange.enter()
    arrange.toggle(0)
    arrange.toggle(6, true) // 0–6: cards 0, 1, 4 and the gap at 6
    arrange.requestRemove(true)
    expect(arrange.confirm.value).toEqual({ kind: 'remove', closeUp: true })
    expect(mocks.arrange).not.toHaveBeenCalled()
    await arrange.confirmPending()
    expect(mocks.arrange).toHaveBeenCalledWith({
      game: 'mtg',
      binderId: 4,
      body: { op: 'remove', positions: [0, 1, 2, 3, 4, 5, 6], close_up: true },
    })
    expect(arrange.confirm.value).toBeNull()
    expect(arrange.notice.value).toBe('Removed 2 cards, cleared 1 gap, closed up 7 pockets.')
  })

  it('a cancelled confirmation sends nothing', () => {
    const arrange = setup()
    arrange.enter()
    arrange.toggle(0)
    arrange.toggle(1)
    arrange.requestRemove(false)
    arrange.cancelConfirm()
    expect(arrange.confirm.value).toBeNull()
    expect(mocks.arrange).not.toHaveBeenCalled()
  })

  it('"Close empty pockets" asks, then compacts the whole binder', async () => {
    mocks.arrange.mockResolvedValue(answer({ moved: 3 }))
    const arrange = setup()
    arrange.enter()
    arrange.requestCompact()
    expect(arrange.confirm.value).toEqual({ kind: 'compact' })
    await arrange.confirmPending()
    expect(mocks.arrange).toHaveBeenCalledWith({
      game: 'mtg',
      binderId: 4,
      body: { op: 'compact', from: 0 },
    })
    expect(arrange.notice.value).toBe('Closed 8 empty pockets — 3 cards and gaps moved back.')
  })
})

describe('messages and reach', () => {
  it('leaving (or entering) ends the last line, a notice or a refusal', async () => {
    mocks.arrange.mockRejectedValueOnce(new ApiError('Slot 3 is in the way.', 409))
    const arrange = setup()
    arrange.startShift(4)
    await arrange.land(2)
    expect(arrange.error.value).toBe('Slot 3 is in the way.')
    arrange.leave()
    expect(arrange.error.value).toBe('')
    mocks.arrange.mockResolvedValueOnce(answer({ moved: 1 }))
    await arrange.insertPocketAt(4)
    expect(arrange.notice.value).toBe('Added an empty pocket at slot 5.')
    arrange.enter()
    expect(arrange.notice.value).toBe('')
  })

  it('reaches the furthest landing while a target is picked', () => {
    const arrange = setup()
    expect(arrange.reach.value).toBeNull()
    // The last card is at 12: from 4 it may start as far as 1079 - (12 - 4).
    arrange.startShift(4)
    expect(arrange.reach.value).toBe(1079 - 8)
    expect(arrange.landingAt(1079 - 8)?.label).toBe('Shift here')
    arrange.cancelTarget()
    expect(arrange.reach.value).toBeNull()
    arrange.enter()
    arrange.toggle(0)
    arrange.toggle(1)
    arrange.startBlockMove()
    expect(arrange.reach.value).toBe(1078)
  })
})
