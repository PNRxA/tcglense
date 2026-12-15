import { describe, expect, it } from 'vitest'

import {
  BINDER_DEFAULT_SORT,
  POCKETS_PER_PAGE,
  binderPageCount,
  binderSharePath,
  binderSortParam,
  canTurn,
  pocketsFor,
  readBinderPage,
  readBinderSort,
  turnPage,
  viewFetch,
  viewLabel,
  viewPages,
  viewStart,
} from '../binder'
import { toSortParam } from '../cardSort'

describe('binder sort', () => {
  it('maps the two orders onto the list sorts, colour onto the binder band key', () => {
    expect(toSortParam(binderSortParam('set'), '')).toEqual({ sort: 'set', dir: 'asc' })
    // Not the catalog's colour-count `color` sort: the API's W-U-B-R-G band key.
    expect(toSortParam(binderSortParam('color'), '')).toEqual({ sort: 'wubrg', dir: 'asc' })
  })

  it('reads ?sort=, clamping anything unknown to the default', () => {
    expect(readBinderSort('color')).toBe('color')
    expect(readBinderSort('set')).toBe('set')
    expect(readBinderSort('price')).toBe(BINDER_DEFAULT_SORT)
    expect(readBinderSort(undefined)).toBe(BINDER_DEFAULT_SORT)
    expect(readBinderSort(['color'])).toBe(BINDER_DEFAULT_SORT)
  })
})

describe('binder pages', () => {
  it('reads ?page= as a positive integer, else page 1', () => {
    expect(readBinderPage('4')).toBe(4)
    expect(readBinderPage('0')).toBe(1)
    expect(readBinderPage('-2')).toBe(1)
    expect(readBinderPage('2.5')).toBe(1)
    expect(readBinderPage('x')).toBe(1)
    expect(readBinderPage(undefined)).toBe(1)
  })

  it('counts pages of nine, never fewer than one', () => {
    expect(POCKETS_PER_PAGE).toBe(9)
    expect(binderPageCount(0)).toBe(1)
    expect(binderPageCount(1)).toBe(1)
    expect(binderPageCount(9)).toBe(1)
    expect(binderPageCount(10)).toBe(2)
    expect(binderPageCount(27)).toBe(3)
  })

  it('opens a spread on its odd page', () => {
    expect(viewStart(1, 2)).toBe(1)
    expect(viewStart(2, 2)).toBe(1)
    expect(viewStart(3, 2)).toBe(3)
    expect(viewStart(4, 2)).toBe(3)
    expect(viewStart(4, 1)).toBe(4)
  })

  it('fetches one page of 9 one-up and one page of 18 for a spread — the same rows', () => {
    expect(viewFetch(1, 1)).toEqual({ page: 1, pageSize: 9 })
    expect(viewFetch(4, 1)).toEqual({ page: 4, pageSize: 9 })
    // Pages 3–4 are rows 18..36 — the 18-row page 2.
    expect(viewFetch(3, 2)).toEqual({ page: 2, pageSize: 18 })
    expect(viewFetch(4, 2)).toEqual({ page: 2, pageSize: 18 })
    expect(viewFetch(1, 2)).toEqual({ page: 1, pageSize: 18 })
    // Row offsets agree: one-up page p starts at 9(p-1); spread page k starts at 18(k-1).
    for (const page of [1, 3, 5, 7]) {
      const spread = viewFetch(page, 2)
      const single = viewFetch(page, 1)
      expect((spread.page - 1) * spread.pageSize).toBe((single.page - 1) * single.pageSize)
    }
  })

  it("shows a spread's blank right-hand page past the end without a number", () => {
    expect(viewPages(1, 2, 5)).toEqual([1, 2])
    expect(viewPages(5, 2, 5)).toEqual([5, null])
    expect(viewPages(5, 1, 5)).toEqual([5])
  })

  it('pads the last page with empty sleeves', () => {
    const rows = Array.from({ length: 12 }, (_, i) => i)
    expect(pocketsFor(rows, 0)).toEqual([0, 1, 2, 3, 4, 5, 6, 7, 8])
    expect(pocketsFor(rows, 1)).toEqual([9, 10, 11, null, null, null, null, null, null])
    expect(pocketsFor(rows, 2)).toEqual(Array(9).fill(null))
  })

  it('turns one view at a time, clamped to the binder', () => {
    // One-up: ±1.
    expect(turnPage(2, 1, 1, 5)).toBe(3)
    expect(turnPage(2, -1, 1, 5)).toBe(1)
    expect(turnPage(1, -1, 1, 5)).toBe(1)
    expect(turnPage(5, 1, 1, 5)).toBe(5)
    // Spread: ±2 from the spread's start, landing on the last spread at most.
    expect(turnPage(1, 1, 2, 5)).toBe(3)
    expect(turnPage(4, 1, 2, 5)).toBe(5)
    expect(turnPage(5, 1, 2, 5)).toBe(5)
    expect(turnPage(4, -1, 2, 5)).toBe(1)
    expect(canTurn(1, -1, 2, 5)).toBe(false)
    expect(canTurn(1, 1, 2, 5)).toBe(true)
    expect(canTurn(5, 1, 2, 5)).toBe(false)
    expect(canTurn(5, 1, 2, 6)).toBe(false)
    expect(canTurn(1, 1, 2, 2)).toBe(false)
    expect(canTurn(1, 1, 1, 2)).toBe(true)
  })

  it('labels the view as "Page X of Y" / "Pages X–Y of Z"', () => {
    expect(viewLabel([3], 10)).toBe('Page 3 of 10')
    expect(viewLabel([3, 4], 10)).toBe('Pages 3–4 of 10')
    expect(viewLabel([5, null], 5)).toBe('Page 5 of 5')
  })

  it('builds the share suffix with the non-default order and a page past the first', () => {
    expect(binderSharePath('set')).toBe('/binder')
    expect(binderSharePath('color')).toBe('/binder?sort=color')
    expect(binderSharePath('color', 3)).toBe('/binder?sort=color&page=3')
    expect(binderSharePath('set', 1)).toBe('/binder')
  })
})
