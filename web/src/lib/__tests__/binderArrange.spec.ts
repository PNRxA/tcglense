import { describe, expect, it } from 'vitest'
import type { BinderDetail } from '@/lib/api'
import {
  arrangeNotice,
  arrangeOccupancy,
  blockLanding,
  canBlockLand,
  canShiftTo,
  compactConfirmTitle,
  describeSummary,
  emptyPocketCount,
  furthestBlockLanding,
  furthestShiftLanding,
  isBinderMoveMode,
  lastOccupied,
  moveLanding,
  movePrompt,
  movesByInsert,
  removeConfirmDetail,
  removeConfirmTitle,
  shiftLanding,
  slotRange,
  sortedPositions,
  summarize,
  togglePageSelection,
  toggleSelection,
  type ArrangeOccupancy,
} from '@/lib/binderArrange'
import { BINDER_MAX_SLOTS } from '@/lib/binderPages'

function occ(cards: number[], gaps: number[] = []): ArrangeOccupancy {
  return { cards: new Set(cards), gaps: new Set(gaps) }
}

describe('arrangeOccupancy', () => {
  it('reads page cards and gaps, never the cover', () => {
    const binder = {
      slots: [{ position: 0 }, { position: 3 }, { position: -1 }],
      reserved: [{ position: 5 }, { position: -2 }],
    } as unknown as Pick<BinderDetail, 'slots' | 'reserved'>
    const o = arrangeOccupancy(binder)
    expect([...o.cards]).toEqual([0, 3])
    expect([...o.gaps]).toEqual([5])
  })
})

describe('lastOccupied', () => {
  it('is the last card or gap at or after `from`', () => {
    expect(lastOccupied(occ([1, 4], [9]))).toBe(9)
    expect(lastOccupied(occ([1, 4]), 2)).toBe(4)
    expect(lastOccupied(occ([1, 4]), 5)).toBe(-1)
    expect(lastOccupied(occ([]))).toBe(-1)
  })
})

describe('canShiftTo', () => {
  const o = occ([2, 3, 6], [8])
  it('never to itself, the cover or past the binder', () => {
    expect(canShiftTo(o, 3, 3)).toBe(false)
    expect(canShiftTo(o, 3, -1)).toBe(false)
    expect(canShiftTo(o, -1, 3)).toBe(false)
    expect(canShiftTo(o, 3, BINDER_MAX_SLOTS)).toBe(false)
  })
  it('leftward only over empty pockets (no card, no gap)', () => {
    expect(canShiftTo(o, 6, 4)).toBe(true)
    expect(canShiftTo(o, 6, 5)).toBe(true)
    expect(canShiftTo(o, 6, 3)).toBe(false)
    expect(canShiftTo(o, 2, 0)).toBe(true)
    // The gap at 8 is in the way of 9 → 7.
    expect(canShiftTo(occ([9], [8]), 9, 7)).toBe(false)
  })
  it('rightward while the last card or gap still fits', () => {
    expect(canShiftTo(o, 3, 4)).toBe(true)
    // Last at 8: from 3 the delta may be up to 1079 - 8.
    expect(canShiftTo(o, 3, 3 + (BINDER_MAX_SLOTS - 1 - 8))).toBe(true)
    expect(canShiftTo(o, 3, 3 + (BINDER_MAX_SLOTS - 8))).toBe(false)
    // Nothing after `from`: a no-op the server accepts.
    expect(canShiftTo(o, 20, 30)).toBe(true)
  })
})

describe('furthest landings', () => {
  it("a shift's is where the last card or gap lands on the last slot", () => {
    const o = occ([2, 3, 6], [8])
    const far = furthestShiftLanding(o, 3)!
    expect(far).toBe(3 + (BINDER_MAX_SLOTS - 1 - 8))
    expect(canShiftTo(o, 3, far)).toBe(true)
    expect(canShiftTo(o, 3, far + 1)).toBe(false)
    // Nothing at or after `from`, or the cover: nothing to reach for.
    expect(furthestShiftLanding(o, 9)).toBeNull()
    expect(furthestShiftLanding(o, -1)).toBeNull()
  })
  it("a block's is where its last pocket lands on the last slot", () => {
    expect(furthestBlockLanding(3)).toBe(BINDER_MAX_SLOTS - 3)
    expect(canBlockLand(3, furthestBlockLanding(3)!)).toBe(true)
    expect(canBlockLand(3, furthestBlockLanding(3)! + 1)).toBe(false)
    expect(furthestBlockLanding(0)).toBeNull()
  })
})

describe('emptyPocketCount', () => {
  it('counts the holes before the last card or gap', () => {
    expect(emptyPocketCount(occ([0, 1, 2]))).toBe(0)
    expect(emptyPocketCount(occ([1, 4], [6]))).toBe(4) // 0, 2, 3, 5
    expect(emptyPocketCount(occ([1, 4], [6]), 3)).toBe(2) // 3, 5
    expect(emptyPocketCount(occ([]))).toBe(0)
  })
})

describe('blocks', () => {
  it('land anywhere they fit', () => {
    expect(canBlockLand(3, 0)).toBe(true)
    expect(canBlockLand(3, BINDER_MAX_SLOTS - 3)).toBe(true)
    expect(canBlockLand(3, BINDER_MAX_SLOTS - 2)).toBe(false)
    expect(canBlockLand(3, -1)).toBe(false)
    expect(canBlockLand(0, 2)).toBe(false)
    expect(blockLanding(2, 5)).toEqual({
      label: 'Insert here',
      aria: 'Move the selection here — Slot 6',
    })
    expect(blockLanding(2, -1)).toBeNull()
  })
})

describe('selection', () => {
  it('a plain click toggles a pocket', () => {
    const one = toggleSelection(new Set(), 4, null, false)
    expect([...one]).toEqual([4])
    expect([...toggleSelection(one, 4, 4, false)]).toEqual([])
  })
  it('a Shift-click adds the run from the anchor, either way, across pages', () => {
    expect(sortedPositions(toggleSelection(new Set([1]), 12, 7, true))).toEqual([
      1, 7, 8, 9, 10, 11, 12,
    ])
    expect(sortedPositions(toggleSelection(new Set(), 3, 6, true))).toEqual([3, 4, 5, 6])
  })
  it('a Shift-click with no anchor is a plain toggle', () => {
    expect([...toggleSelection(new Set(), 3, null, true)]).toEqual([3])
  })
  it('never selects the cover', () => {
    expect([...toggleSelection(new Set(), -1, null, false)]).toEqual([])
  })
  it('"Select page" adds the page, or takes it away once all of it is in', () => {
    const page = [9, 10, 11]
    const added = togglePageSelection(new Set([2, 10]), page)
    expect(sortedPositions(added)).toEqual([2, 9, 10, 11])
    expect(sortedPositions(togglePageSelection(added, page))).toEqual([2])
    expect([...togglePageSelection(new Set(), [])]).toEqual([])
  })
  it('slotRange is inclusive and clamped to the page slots', () => {
    expect(slotRange(3, 1)).toEqual([1, 2, 3])
    expect(slotRange(-2, 0)).toEqual([0])
  })
  it('summarizes and describes what a selection holds', () => {
    const s = summarize(occ([1, 2], [3]), [1, 2, 3, 4, 5])
    expect(s).toEqual({ cards: 2, gaps: 1, empty: 2 })
    expect(describeSummary(s)).toBe('2 cards, 1 gap and 2 empty pockets')
    expect(describeSummary({ cards: 1, gaps: 0, empty: 0 })).toBe('1 card')
    expect(describeSummary({ cards: 0, gaps: 0, empty: 0 })).toBe('nothing')
  })
})

describe('landing spots', () => {
  it('swap mode swaps over a card and moves into an empty pocket', () => {
    expect(moveLanding(1, 4, true, 'swap')).toEqual({
      label: 'Swap',
      aria: 'Move here — Slot 5 (swap)',
    })
    expect(moveLanding(1, 4, false, 'swap')).toEqual({
      label: 'Move here',
      aria: 'Move here — Slot 5',
    })
    expect(moveLanding(4, 4, true, 'swap')).toBeNull()
  })
  it('insert mode inserts between page slots, but swaps at the cover', () => {
    expect(moveLanding(1, 4, true, 'insert')).toEqual({
      label: 'Insert here',
      aria: 'Insert here — Slot 5',
    })
    expect(moveLanding(1, -1, true, 'insert')?.label).toBe('Swap')
    expect(moveLanding(-1, 3, false, 'insert')?.label).toBe('Move here')
    expect(movesByInsert('insert', 1, 4)).toBe(true)
    expect(movesByInsert('insert', -2, 4)).toBe(false)
    expect(movesByInsert('swap', 1, 4)).toBe(false)
  })
  it('a shift offers only where it may go', () => {
    const o = occ([2, 5])
    expect(shiftLanding(o, 5, 3)).toEqual({ label: 'Shift here', aria: 'Shift here — Slot 4' })
    expect(shiftLanding(o, 5, 2)).toBeNull()
    expect(shiftLanding(o, 5, 5)).toBeNull()
  })
  it('knows its modes', () => {
    expect(isBinderMoveMode('swap')).toBe(true)
    expect(isBinderMoveMode('insert')).toBe(true)
    expect(isBinderMoveMode('shift')).toBe(false)
    expect(movePrompt('insert')).toContain('shift along')
    expect(movePrompt('swap')).toContain('swaps')
  })
})

describe('wording', () => {
  it('asks before removing more than one card, with exact counts', () => {
    expect(removeConfirmTitle({ cards: 1, gaps: 4, empty: 0 })).toBeNull()
    expect(removeConfirmTitle({ cards: 12, gaps: 3, empty: 2 })).toBe(
      'Remove 12 cards and clear 3 gaps?',
    )
    expect(removeConfirmTitle({ cards: 2, gaps: 0, empty: 0 })).toBe('Remove 2 cards?')
    expect(removeConfirmTitle({ cards: 2, gaps: 1, empty: 0 })).toBe(
      'Remove 2 cards and clear 1 gap?',
    )
  })
  it('says what a removal does to the pockets and the collection', () => {
    expect(removeConfirmDetail(false, 5, false)).toBe('The pockets stay, empty.')
    expect(removeConfirmDetail(true, 5, true)).toBe(
      'The 5 pockets close up — everything after them moves back. Your collection keeps every card.',
    )
  })
  it('asks before closing empty pockets', () => {
    expect(compactConfirmTitle(14)).toBe('Close 14 empty pockets?')
    expect(compactConfirmTitle(1)).toBe('Close 1 empty pocket?')
  })
  it('words each success from the counts', () => {
    const none = { moved: 0, removed: 0, cleared: 0 }
    expect(arrangeNotice('move', { ...none, moved: 3 })).toBe('Moved 3 cards and gaps.')
    expect(arrangeNotice('move', { ...none, moved: 1 })).toBe('Moved 1 card or gap.')
    expect(arrangeNotice('move', none)).toBe('Nothing moved — it was already there.')
    expect(arrangeNotice('shift', { ...none, moved: 4 })).toBe('Shifted 4 cards and gaps.')
    expect(arrangeNotice('remove', { moved: 9, removed: 2, cleared: 1 }, { closedUp: 3 })).toBe(
      'Removed 2 cards, cleared 1 gap, closed up 3 pockets.',
    )
    expect(arrangeNotice('remove', { ...none, removed: 1 })).toBe('Removed 1 card.')
    expect(arrangeNotice('remove', none, { closedUp: 2 })).toBe('Nothing to remove.')
    expect(arrangeNotice('compact', { ...none, moved: 6 }, { closed: 14 })).toBe(
      'Closed 14 empty pockets — 6 cards and gaps moved back.',
    )
  })
})
