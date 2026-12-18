import type { PrintFace, PrintPlan } from './cardContent'
import type { DrawOp, Layout, TextAlign } from './ops'
import { MAX_PRINT_ROWS, PRINT_WIDTH, RasterSizeError } from './raster'
import {
  measureRuns,
  runFont,
  symbolSize,
  tokenizeCost,
  tokenizeRules,
  wrapRich,
  type FontSpec,
  type Measurer,
  type RichRun,
} from './text'

// The card print layout, sized for a 48 mm (384-dot) strip at 203 dpi. Pure: the plan, a
// measurer and the loaded art's aspect ratios in; a draw list and a height out.
//
// Sizes are in dots (8 dots ≈ 1 mm): rules text at 20 dots is a ~2.5 mm em, about a printed
// card's own rules size, and weights sit a step heavier than on screen because thin strokes
// break up on a thermal head.

export interface LayoutPreset {
  name: 'regular' | 'compact'
  margin: number
  nameFont: FontSpec
  costSize: number
  typeFont: FontSpec
  rulesFont: FontSpec
  /** Line height as a multiple of the font size. */
  leading: number
  /** Extra space between rules paragraphs. */
  paragraphGap: number
  ptFont: FontSpec
  footerFont: FontSpec
  /** Art boxes are full width and at most this tall (taller art is centre-cropped). */
  maxArtHeight: number
}

export const REGULAR_PRESET: LayoutPreset = {
  name: 'regular',
  margin: 6,
  nameFont: { size: 28, weight: 800 },
  costSize: 24,
  typeFont: { size: 21, weight: 700 },
  rulesFont: { size: 21, weight: 500 },
  leading: 1.22,
  paragraphGap: 7,
  ptFont: { size: 28, weight: 800 },
  footerFont: { size: 16, weight: 600 },
  maxArtHeight: 300,
}

/** The step down when a card doesn't fit the strip at the regular size. */
export const COMPACT_PRESET: LayoutPreset = {
  name: 'compact',
  margin: 4,
  nameFont: { size: 24, weight: 800 },
  costSize: 20,
  typeFont: { size: 18, weight: 700 },
  rulesFont: { size: 18, weight: 500 },
  leading: 1.18,
  paragraphGap: 5,
  ptFont: { size: 24, weight: 800 },
  footerFont: { size: 15, weight: 600 },
  maxArtHeight: 190,
}

/** Presets tried in order by {@link fitCardLayout}. */
export const PRESETS: readonly LayoutPreset[] = [REGULAR_PRESET, COMPACT_PRESET]

/** The card is too long for one strip even at the compact size. */
export class PrintTooLongError extends RasterSizeError {
  constructor(public readonly rows: number) {
    super(
      `This card is too long to print on one strip (${rows} rows at the smallest text size; ` +
        `the printer takes at most ${MAX_PRINT_ROWS}).`,
    )
    this.name = 'PrintTooLongError'
  }
}

/** Accumulates ops top-down. */
class Cursor {
  ops: DrawOp[] = []
  y = 0
  constructor(
    readonly preset: LayoutPreset,
    readonly measure: Measurer,
  ) {}

  get left() {
    return this.preset.margin
  }

  get inner() {
    return PRINT_WIDTH - 2 * this.preset.margin
  }

  lineHeight(font: FontSpec) {
    return Math.round(font.size * this.preset.leading)
  }

  /** Draw wrapped runs; returns the line boxes' tops (for aligning things beside line 1). */
  paragraph(runs: RichRun[], font: FontSpec, maxWidth = this.inner, align: TextAlign = 'left') {
    const lines = wrapRich(runs, maxWidth, font, this.measure)
    const lh = this.lineHeight(font)
    const tops: number[] = []
    for (const line of lines) {
      tops.push(this.y)
      const offset =
        align === 'right'
          ? maxWidth - line.width
          : align === 'center'
            ? Math.round((maxWidth - line.width) / 2)
            : 0
      this.placeLine(line.runs, font, this.left + offset, this.y)
      this.y += lh
    }
    return tops
  }

  placeLine(
    runs: { x: number; run: RichRun }[],
    font: FontSpec,
    originX: number,
    top: number,
    lh = this.lineHeight(font),
  ) {
    const baseline = top + Math.round(lh / 2 + font.size * 0.36)
    const cy = baseline - Math.round(font.size * 0.36)
    for (const { x, run } of runs) {
      if (run.kind === 'symbol') {
        this.ops.push({
          kind: 'symbol',
          x: originX + x,
          cy,
          size: symbolSize(font.size),
          body: run.body,
        })
      } else {
        this.ops.push({
          kind: 'text',
          x: originX + x,
          y: baseline,
          text: run.text,
          font: runFont(run, font),
        })
      }
    }
  }

  rule(thickness: number, dash?: [number, number]) {
    this.ops.push({
      kind: 'hline',
      x1: this.left,
      x2: PRINT_WIDTH - this.left,
      y: this.y,
      thickness,
      ...(dash ? { dash } : {}),
    })
    this.y += thickness
  }

  gap(rows: number) {
    this.y += rows
  }
}

function layoutName(c: Cursor, face: PrintFace) {
  const { nameFont, costSize } = c.preset
  const nameRuns: RichRun[] = [{ kind: 'text', text: face.name }]
  const costRuns = face.manaCost ? tokenizeCost(face.manaCost) : []
  // The cost is drawn at its own size; measure it with a font of that size so symbol advances
  // match what `placeLine` will draw.
  const costFont: FontSpec = { size: Math.round(costSize / 0.92), weight: nameFont.weight }
  const costWidth = costRuns.length ? measureRuns(costRuns, costFont, c.measure) : 0
  if (!costRuns.length) {
    c.paragraph(nameRuns, nameFont)
    return
  }
  const sideBySide = costWidth <= c.inner * 0.5
  const nameWidth = sideBySide ? c.inner - costWidth - 8 : c.inner
  const tops = c.paragraph(nameRuns, nameFont, nameWidth)
  const lineRuns = placeRuns(costRuns, costFont, c.measure)
  const costX = c.left + c.inner - costWidth
  if (sideBySide) {
    c.placeLine(lineRuns, costFont, costX, tops[0] ?? 0, c.lineHeight(nameFont))
  } else {
    c.placeLine(lineRuns, costFont, costX, c.y)
    c.y += c.lineHeight(costFont)
  }
}

/** Lay runs end to end on one line (no wrapping) — the mana cost. */
function placeRuns(runs: RichRun[], font: FontSpec, measure: Measurer) {
  let x = 0
  return runs.map((run) => {
    const placed = { x, run }
    x += measureRuns([run], font, measure)
    return placed
  })
}

function layoutArt(c: Cursor, slot: number, aspect: number) {
  const h = Math.min(c.preset.maxArtHeight, Math.round(PRINT_WIDTH / aspect))
  c.gap(2)
  c.ops.push({ kind: 'art', slot, x: 0, y: c.y, w: PRINT_WIDTH, h })
  c.y += h
  c.gap(4)
}

function layoutStats(c: Cursor, face: PrintFace) {
  const label =
    face.power !== null && face.toughness !== null
      ? `${face.power}/${face.toughness}`
      : face.loyalty !== null
        ? `Loyalty ${face.loyalty}`
        : null
  if (!label) return
  const font = c.preset.ptFont
  const padX = 10
  const border = 3
  const textWidth = c.measure.text(label, font)
  const w = Math.ceil(textWidth) + 2 * padX
  const h = Math.round(font.size * 1.35)
  const x = c.left + c.inner - w
  c.gap(4)
  c.ops.push({ kind: 'rect', x, y: c.y, w, h, fill: false, line: border })
  c.ops.push({
    kind: 'text',
    x: x + w / 2,
    y: c.y + Math.round(h / 2 + font.size * 0.36),
    text: label,
    font,
    align: 'center',
  })
  c.y += h
}

function layoutFace(c: Cursor, face: PrintFace, artAspects: readonly (number | null)[]) {
  layoutName(c, face)
  const aspect = face.art === null ? null : (artAspects[face.art] ?? null)
  if (face.art !== null && aspect) layoutArt(c, face.art, aspect)
  else c.gap(4)
  if (face.typeLine) {
    c.paragraph([{ kind: 'text', text: face.typeLine }], c.preset.typeFont)
  }
  if (face.oracleText) {
    c.gap(2)
    c.rule(2)
    c.gap(5)
    const paragraphs = face.oracleText.split('\n').filter((p) => p.trim())
    paragraphs.forEach((paragraph, index) => {
      if (index > 0) c.gap(c.preset.paragraphGap)
      c.paragraph(tokenizeRules(paragraph), c.preset.rulesFont)
    })
  }
  layoutStats(c, face)
}

/** Lay out a card's print plan at one preset. */
export function layoutCard(
  plan: PrintPlan,
  measure: Measurer,
  artAspects: readonly (number | null)[],
  preset: LayoutPreset = REGULAR_PRESET,
): Layout {
  const c = new Cursor(preset, measure)
  c.gap(4)
  plan.faces.forEach((face, index) => {
    if (index > 0) {
      c.gap(10)
      c.rule(2, [8, 6])
      c.gap(8)
    }
    layoutFace(c, face, artAspects)
  })
  c.gap(8)
  c.rule(1)
  c.gap(2)
  c.paragraph([{ kind: 'text', text: plan.footer }], preset.footerFont)
  return { ops: c.ops, height: Math.ceil(c.y) }
}

/**
 * The first preset whose layout fits the strip. Rather than truncate a long card silently, the
 * text steps down once (regular → compact, which also shortens the art); past that it refuses
 * with a {@link PrintTooLongError}.
 */
export function fitCardLayout(
  plan: PrintPlan,
  measure: Measurer,
  artAspects: readonly (number | null)[],
): Layout & { preset: LayoutPreset } {
  let height = 0
  for (const preset of PRESETS) {
    const layout = layoutCard(plan, measure, artAspects, preset)
    if (layout.height <= MAX_PRINT_ROWS) return { ...layout, preset }
    height = layout.height
  }
  throw new PrintTooLongError(height)
}
