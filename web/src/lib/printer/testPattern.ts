import { ditherLuminance, THERMAL_TONE } from './dither'
import type { DrawOp, Layout } from './ops'
import { blankBitmap, PRINT_WIDTH, type Bitmap } from './raster'
import { wrapRich, type FontSpec, type Measurer } from './text'

// The management page's test print: a millimetre ruler across the full printable width (to see
// that all 384 dots burn and nothing is clipped), a grey ramp through the art ditherer (to judge
// the tone curve on this paper), a fine checkerboard (head alignment / dot gain) and a few lines
// of text at the card layout's sizes. Pure; the canvas adapter draws the ops.

/** Dots per millimetre at 203 dpi (≈ 7.99; a 384-dot line is 48 mm). */
const DOTS_PER_MM = PRINT_WIDTH / 48

/** A ruler strip: a tick every millimetre, longer every 5 mm, longest every 10 mm. */
export function rulerBitmap(height = 28): Bitmap {
  const bitmap = blankBitmap(PRINT_WIDTH, height)
  const mark = (x: number, length: number) => {
    for (let y = 0; y < length; y++) {
      for (let dx = 0; dx < 2; dx++) {
        const px = Math.min(PRINT_WIDTH - 1, x + dx)
        bitmap.bits[y * PRINT_WIDTH + px] = 1
      }
    }
  }
  for (let mm = 0; mm <= 48; mm++) {
    const x = Math.min(PRINT_WIDTH - 2, Math.round(mm * DOTS_PER_MM))
    mark(x, mm % 10 === 0 ? height : mm % 5 === 0 ? Math.round(height * 0.65) : height / 3)
  }
  // A baseline along the bottom edge.
  for (let x = 0; x < PRINT_WIDTH; x++) bitmap.bits[(height - 1) * PRINT_WIDTH + x] = 1
  return bitmap
}

/** A left-to-right black→white ramp, dithered exactly like card art. */
export function rampBitmap(height = 40): Bitmap {
  const luminance = new Float32Array(PRINT_WIDTH * height)
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < PRINT_WIDTH; x++) {
      luminance[y * PRINT_WIDTH + x] = (x / (PRINT_WIDTH - 1)) * 255
    }
  }
  // No levels clip: the ramp must show the tone curve, not get stretched by it.
  return ditherLuminance(luminance, PRINT_WIDTH, height, { ...THERMAL_TONE, clip: 0 })
}

/** Checkerboard blocks of 1, 2 and 4 dots side by side. */
export function checkerBitmap(height = 24): Bitmap {
  const bitmap = blankBitmap(PRINT_WIDTH, height)
  const third = PRINT_WIDTH / 3
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < PRINT_WIDTH; x++) {
      const cell = x < third ? 1 : x < 2 * third ? 2 : 4
      if ((Math.floor(x / cell) + Math.floor(y / cell)) % 2 === 0) {
        bitmap.bits[y * PRINT_WIDTH + x] = 1
      }
    }
  }
  return bitmap
}

export interface TestPrintInfo {
  printerName: string
  /** A preformatted timestamp line (the caller owns locale formatting). */
  when: string
}

/** Lay out the test print. */
export function layoutTestPrint(measure: Measurer, info: TestPrintInfo): Layout {
  const ops: DrawOp[] = []
  let y = 4
  const text = (value: string, font: FontSpec, align: 'left' | 'center' = 'left') => {
    const lh = Math.round(font.size * 1.25)
    for (const line of wrapRich([{ kind: 'text', text: value }], PRINT_WIDTH - 12, font, measure)) {
      const lineText = line.runs.map((r) => (r.run.kind === 'text' ? r.run.text : '')).join('')
      ops.push({
        kind: 'text',
        x: align === 'center' ? PRINT_WIDTH / 2 : 6,
        y: y + Math.round(lh / 2 + font.size * 0.36),
        text: lineText,
        font,
        align,
      })
      y += lh
    }
  }
  const bitmap = (b: Bitmap) => {
    ops.push({ kind: 'bitmap', x: 0, y, bitmap: b })
    y += b.height
  }

  text('TCGLense test print', { size: 28, weight: 800 }, 'center')
  text(info.printerName, { size: 21, weight: 700 }, 'center')
  text(info.when, { size: 16, weight: 600 }, 'center')
  y += 8
  bitmap(rulerBitmap())
  const labelFont: FontSpec = { size: 15, weight: 700 }
  const labelY = y + 16
  ops.push({ kind: 'text', x: 0, y: labelY, text: '0', font: labelFont })
  ops.push({
    kind: 'text',
    x: PRINT_WIDTH / 2,
    y: labelY,
    text: '24 mm',
    font: labelFont,
    align: 'center',
  })
  ops.push({ kind: 'text', x: PRINT_WIDTH, y: labelY, text: '48', font: labelFont, align: 'right' })
  y += 26
  bitmap(rampBitmap())
  y += 6
  bitmap(checkerBitmap())
  y += 8
  text(
    'Rules text at print size: Flying, vigilance. Whenever this creature attacks, draw a card.',
    {
      size: 21,
      weight: 500,
    },
  )
  text('(Reminder text is set in italic like this.)', { size: 21, weight: 500, italic: true })
  y += 6
  ops.push({ kind: 'rect', x: 0, y, w: PRINT_WIDTH, h: 30, fill: false, line: 2 })
  ops.push({
    kind: 'text',
    x: PRINT_WIDTH / 2,
    y: y + 21,
    text: 'edge to edge — 384 dots',
    font: { size: 16, weight: 700 },
    align: 'center',
  })
  y += 30
  return { ops, height: y + 4 }
}
