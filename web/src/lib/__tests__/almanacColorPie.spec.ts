import { describe, expect, it } from 'vitest'
import type { AlmanacColorPie } from '@/lib/api'
import { pieCellLabel, pieRows } from '@/lib/almanacColorPie'
import { method, noColors } from './almanacFixtures'

// The colour-pie page's grid.

describe('the colour pie', () => {
  const pie: AlmanacColorPie = {
    method,
    available: true,
    totals: { ...noColors, white: 100, blue: 50, green: 10 },
    tags: [
      {
        slug: 'removal',
        label: 'removal',
        description: null,
        cards: 20,
        counts: { ...noColors, white: 15, blue: 5 },
      },
    ],
    missing_tags: [],
  }

  it('reads a row as who gets the effect', () => {
    const [row] = pieRows(pie, 'tag')
    expect(row!.label).toBe('Removal')
    expect(row!.cells.slice(0, 2).map((c) => c.share)).toEqual([0.75, 0.25])
    expect(pieCellLabel(row!, row!.cells[0]!, 'tag')).toBe(
      'Removal: 75% are white (15 of 20 cards)',
    )
  })

  it('reads a column as how much of the colour does it, a colour with no cards a gap', () => {
    const [row] = pieRows(pie, 'color')
    expect(row!.cells.map((c) => c.share)).toEqual([0.15, 0.1, null, null, 0, null, null])
    expect(pieCellLabel(row!, row!.cells[1]!, 'color')).toBe(
      'Blue: 10% of its cards are removal (5 of 50)',
    )
    expect(pieCellLabel(row!, row!.cells[2]!, 'color')).toBe('Removal, Black: no black cards')
  })
})
