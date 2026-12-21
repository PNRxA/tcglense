import { describe, expect, it } from 'vitest'
import {
  BINDER_MAX_COVER_SLOTS,
  BINDER_MAX_DIM,
  COVER_PAGE,
  coverColumns,
  coverFootprint,
  coverPocketWidth,
  coverPocketNumber,
  coverPositions,
  coverRows,
  isCoverPosition,
  landingPage,
  nextFreeCoverPocket,
  pageQueryValue,
  placesText,
  slotName,
  BINDER_MAX_SLOTS,
  BINDER_MIN_DIM,
  CARD_ASPECT,
  MINIATURE_BOX,
  binderCardIds,
  clampPage,
  filledPageCount,
  maxPages,
  nextFreeSlot,
  pageCount,
  pageFromQuery,
  pageMiniature,
  pageOf,
  pagePositions,
  pageSize,
  pagesLabel,
  placeableFinishes,
  spreadStart,
  usedPositions,
} from '@/lib/binderPages'
import { makeCard } from '@/test/fixtures'

// A page is derived from the stored linear position, never stored: re-shaping reflows.
describe('binderPages', () => {
  it('derives a page from the position and shape', () => {
    expect(pageSize(3, 3)).toBe(9)
    expect(pageOf(0, 3, 3)).toBe(0)
    expect(pageOf(8, 3, 3)).toBe(0)
    expect(pageOf(9, 3, 3)).toBe(1)
    // The same slot reflows onto another page when the shape changes.
    expect(pageOf(9, 2, 2)).toBe(2)
    expect(pageOf(9, 6, 6)).toBe(0)
  })

  it('offers every filled page plus one empty page, within the cap', () => {
    expect(pageCount([], 3, 3)).toBe(1)
    expect(pageCount([0], 3, 3)).toBe(2)
    expect(pageCount([0, 20], 3, 3)).toBe(4)
    expect(maxPages(6, 6)).toBe(30)
    expect(maxPages(3, 3)).toBe(120)
    expect(pageCount([BINDER_MAX_SLOTS - 1], 6, 6)).toBe(30)
  })

  it('reaches as far as a landing spot being picked, within the cap', () => {
    // Without a reach (or one inside the usual pages) nothing changes.
    expect(pageCount([0, 20], 3, 3, null)).toBe(4)
    expect(pageCount([0, 20], 3, 3, 30)).toBe(4)
    // Slot 80 sits on page 9 (0-based 8).
    expect(pageCount([0, 20], 3, 3, 80)).toBe(9)
    expect(pageCount([], 3, 3, 9)).toBe(2)
    expect(pageCount([0], 3, 3, BINDER_MAX_SLOTS - 1)).toBe(120)
    expect(pageCount([0], 3, 3, 99_999)).toBe(120)
    expect(pageCount([0], 3, 3, -1)).toBe(2)
  })

  it('counts the pages holding cards, the capped last page included', () => {
    expect(filledPageCount([], 3, 3)).toBe(1)
    expect(filledPageCount([0], 3, 3)).toBe(1)
    expect(filledPageCount([0, 20], 3, 3)).toBe(3)
    // A card on the last page the cap allows: no extra page exists, and it still counts.
    expect(filledPageCount([BINDER_MAX_SLOTS - 1], 6, 6)).toBe(30)
    expect(filledPageCount([BINDER_MAX_SLOTS - 1], 6, 6)).toBe(maxPages(6, 6))
  })

  it('lists a page positions in reading order, never past the cap', () => {
    expect(pagePositions(1, 2, 2)).toEqual([4, 5, 6, 7])
    // 1080 / 7 slots is not whole: the last page is cut at the cap.
    const last = maxPages(1, 7) - 1
    const positions = pagePositions(last, 1, 7)
    expect(positions[positions.length - 1]).toBe(BINDER_MAX_SLOTS - 1)
  })

  it('aligns spreads and clamps pages', () => {
    expect(spreadStart(3, 2)).toBe(2)
    expect(spreadStart(4, 2)).toBe(4)
    expect(spreadStart(3, 1)).toBe(3)
    expect(clampPage(9, 3)).toBe(2)
    expect(clampPage(-1, 3)).toBe(0)
    expect(clampPage(Number.NaN, 3)).toBe(0)
  })

  it('reads a 1-based ?page=', () => {
    expect(pageFromQuery('3')).toBe(2)
    expect(pageFromQuery(['2'])).toBe(1)
    expect(pageFromQuery('0')).toBe(0)
    expect(pageFromQuery('x')).toBe(0)
    expect(pageFromQuery(undefined)).toBe(0)
  })

  it('finds the next free slot, wrapping to the start', () => {
    expect(nextFreeSlot(new Set([0, 1, 3]))).toBe(2)
    expect(nextFreeSlot(new Set([0, 1, 3]), 3)).toBe(4)
    const nearlyFull = new Set(Array.from({ length: BINDER_MAX_SLOTS }, (_, i) => i))
    nearlyFull.delete(5)
    expect(nextFreeSlot(nearlyFull, 100)).toBe(5)
    nearlyFull.add(5)
    expect(nextFreeSlot(nearlyFull)).toBeNull()
  })

  it('words the pages a card sits on', () => {
    expect(pagesLabel([12, 0, 3], 2, 2)).toEqual([1, 4])
  })

  it('reads placeable finishes off the prices', () => {
    const priced = (
      usd: string | null,
      usd_foil: string | null,
      usd_etched: string | null = null,
    ) =>
      makeCard('c', {
        prices: { usd, usd_foil, usd_etched, eur: null, tix: null },
      })
    expect(placeableFinishes(priced('1.00', '2.00'))).toEqual({ regular: true, foil: true })
    expect(placeableFinishes(priced('1.00', null))).toEqual({ regular: true, foil: false })
    expect(placeableFinishes(priced(null, '2.00'))).toEqual({ regular: false, foil: true })
    expect(placeableFinishes(priced(null, null, '3.00'))).toEqual({ regular: false, foil: true })
    expect(placeableFinishes(priced(null, null))).toEqual({ regular: true, foil: true })
  })

  it('counts reserved slots as used, so trailing gap pages are reachable', () => {
    const card = makeCard('sol')
    const binder = {
      slots: [{ position: 0, foil: false, card, price_usd: null, missing_from_collection: false }],
      reserved: [{ position: 20, card, fill_copy: null }],
    }
    expect(usedPositions(binder)).toEqual([0, 20])
    // 3×3 pages: slot 20 is on page 3, so three pages hold something, plus one to add to.
    expect(filledPageCount(usedPositions(binder), 3, 3)).toBe(3)
    expect(pageCount(usedPositions(binder), 3, 3)).toBe(4)
  })

  it('lists the filled cards in slot order, each printing once, for the modal to step through', () => {
    const slot = (position: number, card: ReturnType<typeof makeCard> | null) => ({
      position,
      foil: false,
      card,
      price_usd: null,
      missing_from_collection: false,
    })
    // Out of order on the wire, a repeated printing, and a card gone from the catalog.
    const slots = [
      slot(7, makeCard('c')),
      slot(0, makeCard('a')),
      slot(3, makeCard('b')),
      slot(5, makeCard('a')),
      slot(4, null),
    ]
    expect(binderCardIds(slots)).toEqual(['a', 'b', 'c'])
    expect(binderCardIds([])).toEqual([])
  })

  it('fits every page shape inside the same miniature box, card-shaped', () => {
    const near = (a: number, b: number) => expect(a).toBeCloseTo(b, 6)
    for (let rows = BINDER_MIN_DIM; rows <= BINDER_MAX_DIM; rows++) {
      for (let cols = BINDER_MIN_DIM; cols <= BINDER_MAX_DIM; cols++) {
        const m = pageMiniature(rows, cols)
        expect(m.width).toBeLessThanOrEqual(MINIATURE_BOX + 1e-9)
        expect(m.height).toBeLessThanOrEqual(MINIATURE_BOX + 1e-9)
        expect(m.cellWidth).toBeGreaterThan(0)
        near(m.cellWidth / m.cellHeight, CARD_ASPECT)
        // The binding side fills the box: the page is as large as it can be.
        near(Math.max(m.width, m.height), MINIATURE_BOX)
      }
    }
  })

  it('draws the extreme shapes as strips and squares within the box', () => {
    // 1 × 1 and 3 × 3 and 6 × 6: a card is taller than wide, so height binds.
    for (const n of [1, 3, 6]) {
      const m = pageMiniature(n, n)
      expect(m.height).toBeCloseTo(MINIATURE_BOX, 6)
      expect(m.width).toBeLessThan(m.height)
    }
    expect(pageMiniature(1, 1).cellWidth).toBeCloseTo(86 * CARD_ASPECT, 6)
    // 6 rows × 1 column: a tall thin strip.
    const tall = pageMiniature(6, 1)
    expect(tall.height).toBeCloseTo(MINIATURE_BOX, 6)
    expect(tall.width).toBeLessThan(MINIATURE_BOX / 3)
    // 1 row × 6 columns: a short wide strip.
    const wide = pageMiniature(1, 6)
    expect(wide.width).toBeCloseTo(MINIATURE_BOX, 6)
    expect(wide.height).toBeLessThan(MINIATURE_BOX / 2)
    expect(wide.cellWidth).toBeCloseTo((86 - 5 * 2) / 6, 6)
    // A box of another size scales the same way.
    expect(pageMiniature(6, 6, 48).height).toBeCloseTo(48, 6)
  })

  describe('the front cover', () => {
    it('lays its pockets at negative positions, in pocket order', () => {
      expect(coverPositions(0)).toEqual([])
      expect(coverPositions(3)).toEqual([-1, -2, -3])
      expect(coverPositions(99)).toHaveLength(BINDER_MAX_COVER_SLOTS)
      expect(coverPositions(-2)).toEqual([])
      expect(isCoverPosition(-1)).toBe(true)
      expect(isCoverPosition(0)).toBe(false)
      expect(coverPocketNumber(-1)).toBe(1)
      expect(coverPocketNumber(-12)).toBe(12)
    })

    it('one row up to three pockets, then a near-square grid', () => {
      const shape = (n: number) => [coverColumns(n), coverRows(n)]
      expect(shape(1)).toEqual([1, 1])
      expect(shape(2)).toEqual([2, 1])
      expect(shape(3)).toEqual([3, 1])
      expect(shape(4)).toEqual([2, 2])
      expect(shape(5)).toEqual([3, 2])
      expect(shape(6)).toEqual([3, 2])
      expect(shape(7)).toEqual([3, 3])
      expect(shape(9)).toEqual([3, 3])
      expect(shape(10)).toEqual([4, 3])
      expect(shape(12)).toEqual([4, 3])
    })

    // The display window a desktop cover of this footprint leaves (rem): its max width, the
    // drawn height `width / aspect`, less the spine (sm:w-8), the p-6 padding, a one-line
    // sm:text-2xl title and the sm:gap-4 under it — BinderCoverPage's layout.
    const desktopPocket = (rows: number, cols: number, slots: number) => {
      const { width, aspect } = coverFootprint(rows, cols, slots)
      const windowWidth = width - 2 - 3
      const windowHeight = width / aspect - 3 - 2 - 1
      return coverPocketWidth(windowWidth, windowHeight, slots)
    }

    it('keeps the page footprint for common shapes, so the turn to page 1 does not jump', () => {
      // The page's own footprint: 9.5rem a column (min 19) + the spine, 14rem a row + header.
      const page = (rows: number, cols: number) => ({
        width: Math.max(cols * 9.5, 19) + 2,
        height: rows * 14 + 3.5,
      })
      for (const [rows, cols, slots] of [
        [3, 3, 1],
        [3, 3, 2],
        [3, 3, 3],
        [3, 3, 4],
        [4, 4, 12],
        [3, 4, 6],
        [4, 3, 9],
      ] as const) {
        const f = coverFootprint(rows, cols, slots)
        expect({ width: f.width, height: f.height }).toEqual(page(rows, cols))
      }
      // 3 × 3, three pockets: 30.5 × 45.5rem, as before.
      expect(coverFootprint(3, 3, 3)).toEqual({ width: 30.5, height: 45.5, aspect: 30.5 / 45.5 })
    })

    it('grows a small page for its own window rather than shrinking the pockets', () => {
      // 1 × 1 page, 12 pockets (4 × 3): wide enough for four, tall enough for three rows.
      expect(coverFootprint(1, 1, 12)).toEqual({ width: 33, height: 37.5, aspect: 33 / 37.5 })
      // 1 × 2 page, 8 pockets (3 × 3).
      expect(coverFootprint(1, 2, 8)).toEqual({ width: 26.5, height: 37.5, aspect: 26.5 / 37.5 })
      // The aspect stays book-like either way.
      expect(coverFootprint(6, 1, 1).aspect).toBe(0.62)
      expect(coverFootprint(1, 6, 1).aspect).toBe(1.25)
    })

    it('leaves every pocket readable on desktop, whatever the page and pocket count', () => {
      for (let rows = 1; rows <= BINDER_MAX_DIM; rows++) {
        for (let cols = 1; cols <= BINDER_MAX_DIM; cols++) {
          for (let slots = 1; slots <= BINDER_MAX_COVER_SLOTS; slots++) {
            expect(desktopPocket(rows, cols, slots), `${rows}×${cols}, ${slots}`).toBeGreaterThan(
              5.5,
            )
          }
        }
      }
    })

    it('sizes a pocket by the tighter axis, capped', () => {
      // 4 × 3 in a 28 × 31.5rem window: (28 - 1 - 1.5) / 4 wide vs ((31.5 - 1 - 1) / 3 - 1.4)
      // card-heights tall — the height wins.
      expect(coverPocketWidth(28, 31.5, 12)).toBeCloseTo(((29.5 / 3 - 1.4) * 61) / 85, 6)
      expect(coverPocketWidth(100, 100, 1)).toBe(12)
      expect(coverPocketWidth(1, 1, 12)).toBe(0)
    })

    it('is a view before page 0, never a numbered page', () => {
      expect(pageOf(-1, 3, 3)).toBe(COVER_PAGE)
      // Floor division would put -12 on "page -12" of a 1 × 1 binder: the sentinel instead.
      expect(pageOf(-12, 1, 1)).toBe(COVER_PAGE)
      // Page counts read page slots only.
      expect(pageCount([-1, -2], 3, 3)).toBe(1)
      expect(filledPageCount([-3], 3, 3)).toBe(1)
      expect(pageCount([-1, 9], 3, 3)).toBe(3)
      // The next free page slot never offers the cover.
      expect(nextFreeSlot(new Set([-1]), -1)).toBe(0)
    })

    it('names a slot for a sentence', () => {
      expect(slotName(3)).toBe('slot 4')
      expect(slotName(-2)).toBe('cover pocket 2')
    })

    it('finds the next free cover pocket, wrapping round the cover', () => {
      expect(nextFreeCoverPocket(new Set([-1]), 3, -1)).toBe(-2)
      expect(nextFreeCoverPocket(new Set([-1, -2]), 3, -2)).toBe(-3)
      expect(nextFreeCoverPocket(new Set([-2, -3]), 3, -3)).toBe(-1)
      expect(nextFreeCoverPocket(new Set([-1, -2, -3]), 3, -1)).toBeNull()
      expect(nextFreeCoverPocket(new Set(), 0)).toBeNull()
      expect(nextFreeCoverPocket(new Set([5]), 2)).toBe(-1)
    })

    it('opens on the cover, and words the ?page= for each view', () => {
      expect(landingPage(0)).toBe(0)
      expect(landingPage(2)).toBe(COVER_PAGE)
      // No ?page=: the landing view.
      expect(pageFromQuery(undefined, 2)).toBe(COVER_PAGE)
      expect(pageFromQuery(undefined, 0)).toBe(0)
      expect(pageFromQuery('cover', 2)).toBe(COVER_PAGE)
      // A ?page=cover on a binder without one falls back to page 1.
      expect(pageFromQuery('cover', 0)).toBe(0)
      expect(pageFromQuery('1', 2)).toBe(0)
      expect(pageFromQuery('nonsense', 2)).toBe(COVER_PAGE)
      // The link: bare for the landing view, else explicit — page 1 of a covered binder too.
      expect(pageQueryValue(COVER_PAGE, 2)).toBeUndefined()
      expect(pageQueryValue(0, 2)).toBe('1')
      expect(pageQueryValue(2, 2)).toBe('3')
      expect(pageQueryValue(0, 0)).toBeUndefined()
      expect(pageQueryValue(2, 0)).toBe('3')
      expect(pageQueryValue(COVER_PAGE, 0)).toBeUndefined()
    })

    it('words where a card sits, the cover first', () => {
      expect(pagesLabel([-1, 12, 0], 2, 2)).toEqual([1, 4])
      expect(placesText([-1], 3, 3)).toBe('cover')
      expect(placesText([3], 3, 3)).toBe('page 1')
      expect(placesText([0, 9, 10], 3, 3)).toBe('pages 1, 2')
      expect(placesText([-2, 20, 40], 3, 3)).toBe('cover, pages 3, 5')
      expect(placesText([-2, 20], 3, 3)).toBe('cover, page 3')
    })
  })
})
