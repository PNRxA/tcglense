import { describe, expect, it } from 'vitest'
import {
  CARD_SIZE_GRID_CLASS,
  CARD_SIZE_OPTIONS,
  DECK_CARD_SIZE_GRID_CLASS,
  DETAIL_CARD_SIZE_GRID_CLASS,
  ZONE_CARD_SIZE_GRID_CLASS,
} from '../cardSize'

// The classes that apply below the wide-screen step (`max-w-page` at its full width).
const belowWide = (classes: string) =>
  classes.split(' ').filter((c) => !c.startsWith('min-[112rem]:'))

describe('card size grid maps', () => {
  it('covers every offered size in every density map', () => {
    for (const map of [
      CARD_SIZE_GRID_CLASS,
      DETAIL_CARD_SIZE_GRID_CLASS,
      ZONE_CARD_SIZE_GRID_CLASS,
      DECK_CARD_SIZE_GRID_CLASS,
    ]) {
      for (const option of CARD_SIZE_OPTIONS) {
        expect(map[option.value]).toBeTruthy()
      }
    }
  })

  it('keeps the deck medium density on the historical deck-grid layout', () => {
    // The pre-#562 deck grid, so the default size is a zero-visual-change rollout.
    expect(belowWide(DECK_CARD_SIZE_GRID_CLASS.medium).join(' ')).toBe(
      'grid-cols-3 sm:grid-cols-4 md:grid-cols-5 lg:grid-cols-6',
    )
  })

  it('keeps the catalog medium density on the historical catalog layout', () => {
    // Everything past the historical list applies only beside a browse page's filter column.
    const classes = belowWide(CARD_SIZE_GRID_CLASS.medium)
    expect(classes.filter((c) => !c.includes('in-data-filter-column:')).join(' ')).toBe(
      'grid-cols-2 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5 xl:grid-cols-6',
    )
  })

  it('gives up columns beside the filter column, at xl and up only', () => {
    for (const option of CARD_SIZE_OPTIONS) {
      const beside = CARD_SIZE_GRID_CLASS[option.value]
        .split(' ')
        .filter((c) => c.includes('in-data-filter-column:'))
      expect(beside.length).toBeGreaterThan(0)
      expect(beside.every((c) => /^(xl|2xl|min-\[(88|112)rem\]):/.test(c))).toBe(true)
    }
  })

  it('gains columns at the full page width, fewer beside the filter column', () => {
    const wide = (classes: string, prefix: string) =>
      Number(
        classes
          .split(' ')
          .find((c) => c.startsWith(`${prefix}grid-cols-`))
          ?.replace(`${prefix}grid-cols-`, ''),
      )
    for (const { value } of CARD_SIZE_OPTIONS) {
      const classes = CARD_SIZE_GRID_CLASS[value]
      const full = wide(classes, 'min-[112rem]:')
      const beside = wide(classes, 'min-[112rem]:in-data-filter-column:')
      expect(full).toBeGreaterThan(wide(classes, 'xl:'))
      expect(beside).toBeLessThanOrEqual(full)
      expect(beside).toBeGreaterThan(wide(classes, 'min-[88rem]:in-data-filter-column:'))
    }
  })
})
