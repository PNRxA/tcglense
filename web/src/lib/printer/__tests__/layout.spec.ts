import { describe, expect, it } from 'vitest'
import { cardPrintPlan, type PrintableCard } from '../cardContent'
import { COMPACT_PRESET, PrintTooLongError, fitCardLayout, layoutCard } from '../layout'
import { layoutTestPrint } from '../testPattern'
import { MAX_PRINT_ROWS, PRINT_WIDTH } from '../raster'
import { fakeMeasurer } from './fakeMeasurer'

function card(overrides: Partial<PrintableCard> = {}): PrintableCard {
  return {
    id: 'abc',
    name: 'Grizzly Bears',
    set_code: 'lea',
    collector_number: '198',
    rarity: 'common',
    mana_cost: '{1}{G}',
    type_line: 'Creature — Bear',
    oracle_text: null,
    power: '2',
    toughness: '2',
    loyalty: null,
    layout: 'normal',
    has_image: true,
    faces: [],
    ...overrides,
  }
}

describe('layoutCard', () => {
  it('lays out name + cost, art, type line and the P/T box', () => {
    const layout = layoutCard(cardPrintPlan(card()), fakeMeasurer, [1.4])
    const texts = layout.ops.flatMap((op) => (op.kind === 'text' ? [op.text] : []))
    expect(texts).toContain('Grizzly Bears')
    expect(texts).toContain('Creature — Bear')
    expect(texts).toContain('2/2')
    expect(texts).toContain('LEA · #198 · C')
    const symbols = layout.ops.flatMap((op) => (op.kind === 'symbol' ? [op.body] : []))
    expect(symbols).toEqual(['1', 'G'])
    const art = layout.ops.find((op) => op.kind === 'art')
    expect(art).toMatchObject({ slot: 0, x: 0, w: PRINT_WIDTH, h: Math.round(PRINT_WIDTH / 1.4) })
  })

  it('keeps every op inside the 384-dot line', () => {
    const plan = cardPrintPlan(card({ oracle_text: 'Trample\nWhenever this attacks, draw.' }))
    // [left, right] extents of every left-aligned text run and symbol.
    const extents = layoutCard(plan, fakeMeasurer, [1.4]).ops.flatMap((op) => {
      if (op.kind === 'text' && (op.align ?? 'left') === 'left') {
        return [[op.x, op.x + fakeMeasurer.text(op.text, op.font)]]
      }
      return op.kind === 'symbol' ? [[op.x, op.x + op.size]] : []
    })
    expect(extents.length).toBeGreaterThan(0)
    expect(extents.filter(([l, r]) => l! < 0 || r! > PRINT_WIDTH)).toEqual([])
  })

  it('prints the text-only layout when the art did not load', () => {
    const layout = layoutCard(cardPrintPlan(card()), fakeMeasurer, [null])
    expect(layout.ops.some((op) => op.kind === 'art')).toBe(false)
  })

  it('caps tall art at the preset height', () => {
    const layout = layoutCard(cardPrintPlan(card()), fakeMeasurer, [0.5])
    expect(layout.ops.find((op) => op.kind === 'art')).toMatchObject({ h: 300 })
  })

  it('prints loyalty for a planeswalker', () => {
    const plan = cardPrintPlan(card({ power: null, toughness: null, loyalty: '4' }))
    const texts = layoutCard(plan, fakeMeasurer, [1.4]).ops.flatMap((op) =>
      op.kind === 'text' ? [op.text] : [],
    )
    expect(texts).toContain('Loyalty 4')
  })

  it('separates the faces of a double-faced card with a dashed rule', () => {
    const face = {
      name: 'Side',
      mana_cost: null,
      type_line: 'Creature',
      oracle_text: null,
      power: '1',
      toughness: '1',
      loyalty: null,
    }
    const plan = cardPrintPlan(card({ layout: 'transform', faces: [face, face] }))
    const layout = layoutCard(plan, fakeMeasurer, [1.4, 1.4])
    expect(layout.ops.filter((op) => op.kind === 'hline' && op.dash)).toHaveLength(1)
    expect(layout.ops.filter((op) => op.kind === 'art')).toHaveLength(2)
  })
})

describe('fitCardLayout', () => {
  const long = (paragraphs: number) =>
    cardPrintPlan(
      card({
        oracle_text: Array(paragraphs)
          .fill('Lorem ipsum dolor sit amet, consectetur adipiscing.')
          .join('\n'),
      }),
    )

  it('uses the regular size when it fits', () => {
    expect(fitCardLayout(long(2), fakeMeasurer, [1.4]).preset.name).toBe('regular')
  })

  it('steps down to the compact size rather than truncate', () => {
    const plan = long(22)
    expect(layoutCard(plan, fakeMeasurer, [1.4]).height).toBeGreaterThan(MAX_PRINT_ROWS)
    const fitted = fitCardLayout(plan, fakeMeasurer, [1.4])
    expect(fitted.preset).toBe(COMPACT_PRESET)
    expect(fitted.height).toBeLessThanOrEqual(MAX_PRINT_ROWS)
  })

  it('refuses with a clear error when even the compact size is too long', () => {
    expect(() => fitCardLayout(long(80), fakeMeasurer, [1.4])).toThrow(PrintTooLongError)
    expect(() => fitCardLayout(long(80), fakeMeasurer, [1.4])).toThrow(/too long to print/)
  })
})

describe('layoutTestPrint', () => {
  it('fits the strip and names the printer', () => {
    const layout = layoutTestPrint(fakeMeasurer, { printerName: 'Desk', when: 'now' })
    expect(layout.height).toBeLessThanOrEqual(MAX_PRINT_ROWS)
    expect(layout.ops.some((op) => op.kind === 'text' && op.text === 'Desk')).toBe(true)
    expect(layout.ops.filter((op) => op.kind === 'bitmap')).toHaveLength(3)
  })
})
