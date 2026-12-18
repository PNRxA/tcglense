import { cardImageUrl } from '@/lib/api/catalog'
import { parseManaText } from '@/lib/mana'
import { cardPrintPlan, type ArtSource, type PrintableCard } from './cardContent'
import { ditherLuminance } from './dither'
import { fitCardLayout, type LayoutPreset } from './layout'
import type { DrawOp, Layout } from './ops'
import {
  overlayBitmap,
  packBitmap,
  PRINT_WIDTH,
  rgbaToLuminance,
  thresholdBitmap,
  trimTrailingWhiteRows,
  type Bitmap,
  type PackedRaster,
} from './raster'
import { layoutTestPrint, type TestPrintInfo } from './testPattern'
import type { FontSpec, Measurer } from './text'

// The thin canvas adapter: the only part of the print engine that touches the DOM. It loads
// fonts and art, measures text for the pure layout, draws the layout's ops, and turns pixels
// into the 1-bit raster — text and rules by plain threshold (so glyph edges stay crisp), art
// through the ditherer (`dither.ts`), composed by OR.
//
// Art comes from the card image proxy's `art_crop` slot — the same lazily cached endpoint every
// card image uses, one request per printed face, never a bulk path. It is fetched as a blob and
// decoded with `createImageBitmap`: a blob-decoded image never taints the canvas (and `fetch`
// itself enforces CORS should `VITE_API_URL` point elsewhere), so `getImageData` always works.
// Any art failure (network, CORS, a card without an image) degrades to the text-only layout.

/** The SPA's own self-hosted sans (Inter, imported in `main.ts`), then system fallbacks. */
export const PRINT_FONT_FAMILY = "'Inter Variable', Inter, system-ui, sans-serif"
/** The `mana-font` icon font (also imported in `main.ts`) — mana symbols, offline. */
const MANA_FONT_FAMILY = 'Mana'
/** Luminance at or below which an anti-aliased text pixel burns. A touch above mid-grey so
 *  strokes keep their weight after thresholding. */
const TEXT_THRESHOLD = 150
/** White rows kept under the last ink, so the tear-off doesn't clip the footer. */
const BOTTOM_MARGIN = 12

export function cssFont(font: FontSpec, family = PRINT_FONT_FAMILY): string {
  return `${font.italic ? 'italic ' : ''}${font.weight} ${font.size}px ${family}`
}

/** Make sure the fonts the print uses are loaded before anything is measured or drawn. */
export async function ensurePrintFonts(): Promise<void> {
  if (typeof document === 'undefined' || !document.fonts) return
  const wanted = [400, 500, 600, 700, 800].map((weight) => cssFont({ size: 20, weight }))
  await Promise.all([
    ...wanted.map((font) => document.fonts.load(font).catch(() => [])),
    document.fonts.load(`20px ${MANA_FONT_FAMILY}`, '\ue600').catch(() => []),
  ])
}

// ---------- Mana symbols ----------

const glyphCache = new Map<string, string | null>()

/**
 * The mana-font glyph for a `{body}` symbol, read off the icon font's own CSS (`.ms-<suffix>`'s
 * `::before` content) so there's no second codepoint table to keep in step. Null when the symbol
 * isn't one we render, or is a two-part glyph (hybrids draw `::before` + `::after`) — those print
 * as their text (`W/U`) instead.
 */
export function symbolGlyph(body: string): string | null {
  const cached = glyphCache.get(body)
  if (cached !== undefined) return cached
  let glyph: string | null = null
  const token = parseManaText(`{${body}}`)[0]
  if (token?.type === 'symbol' && typeof document !== 'undefined') {
    const el = document.createElement('i')
    el.className = `ms ${token.className}`
    el.style.position = 'absolute'
    el.style.visibility = 'hidden'
    document.body.appendChild(el)
    const before = getComputedStyle(el, '::before').content
    const after = getComputedStyle(el, '::after').content
    el.remove()
    const unquote = (value: string) =>
      value && value !== 'none' && value !== 'normal' ? value.replace(/^["']|["']$/g, '') : ''
    const main = unquote(before)
    if (main && Array.from(main).length === 1 && !unquote(after)) glyph = main
  }
  glyphCache.set(body, glyph)
  return glyph
}

/** A symbol's text fallback label (`2/W`, `H`) font. */
function symbolTextFont(size: number): FontSpec {
  return { size: Math.round(size * 0.62), weight: 800 }
}

function symbolWidth(ctx: CanvasRenderingContext2D, body: string, size: number): number {
  if (symbolGlyph(body)) return size + 2
  ctx.font = cssFont(symbolTextFont(size))
  return Math.max(size, Math.ceil(ctx.measureText(body).width) + 8) + 2
}

/** A `measureText`-backed {@link Measurer} for the pure layout. */
export function canvasMeasurer(ctx: CanvasRenderingContext2D): Measurer {
  return {
    text(text, font) {
      ctx.font = cssFont(font)
      return ctx.measureText(text).width
    },
    symbol(body, size) {
      return symbolWidth(ctx, body, size)
    },
  }
}

// ---------- Drawing ----------

function makeCanvas(width: number, height: number) {
  const canvas = document.createElement('canvas')
  canvas.width = width
  canvas.height = height
  const ctx = canvas.getContext('2d', { willReadFrequently: true })
  if (!ctx) throw new Error('Canvas is not available in this browser.')
  return { canvas, ctx }
}

function drawSymbol(ctx: CanvasRenderingContext2D, op: Extract<DrawOp, { kind: 'symbol' }>) {
  const glyph = symbolGlyph(op.body)
  const width = symbolWidth(ctx, op.body, op.size) - 2
  const r = op.size / 2
  ctx.fillStyle = '#000'
  ctx.beginPath()
  if (width <= op.size) {
    ctx.arc(op.x + r, op.cy, r, 0, Math.PI * 2)
  } else {
    // A pill for a text fallback wider than the disc.
    ctx.roundRect(op.x, op.cy - r, width, op.size, r)
  }
  ctx.fill()
  ctx.fillStyle = '#fff'
  ctx.textAlign = 'center'
  ctx.textBaseline = 'middle'
  if (glyph) {
    ctx.font = `${Math.round(op.size * 0.72)}px ${MANA_FONT_FAMILY}`
    ctx.fillText(glyph, op.x + width / 2, op.cy + op.size * 0.04)
  } else {
    ctx.font = cssFont(symbolTextFont(op.size))
    ctx.fillText(op.body, op.x + width / 2, op.cy + op.size * 0.04)
  }
  ctx.textBaseline = 'alphabetic'
}

function drawLineOps(ctx: CanvasRenderingContext2D, ops: DrawOp[]) {
  ctx.fillStyle = '#000'
  ctx.strokeStyle = '#000'
  for (const op of ops) {
    switch (op.kind) {
      case 'text':
        ctx.fillStyle = '#000'
        ctx.font = cssFont(op.font)
        ctx.textAlign = op.align ?? 'left'
        ctx.textBaseline = 'alphabetic'
        ctx.fillText(op.text, op.x, op.y)
        break
      case 'symbol':
        drawSymbol(ctx, op)
        break
      case 'rect':
        ctx.fillStyle = '#000'
        if (op.fill) {
          ctx.fillRect(op.x, op.y, op.w, op.h)
        } else {
          const line = op.line ?? 1
          ctx.fillRect(op.x, op.y, op.w, line)
          ctx.fillRect(op.x, op.y + op.h - line, op.w, line)
          ctx.fillRect(op.x, op.y, line, op.h)
          ctx.fillRect(op.x + op.w - line, op.y, line, op.h)
        }
        break
      case 'hline': {
        ctx.fillStyle = '#000'
        const [on, off] = op.dash ?? [op.x2 - op.x1, 0]
        for (let x = op.x1; x < op.x2; x += on + off) {
          ctx.fillRect(x, op.y, Math.min(on, op.x2 - x), op.thickness)
        }
        break
      }
      case 'art':
      case 'bitmap':
        break
    }
  }
}

/** Draw `image` centre-cropped to `w × h` and dither it. */
function ditherArt(image: ImageBitmap, w: number, h: number): Bitmap {
  const { ctx } = makeCanvas(w, h)
  ctx.fillStyle = '#fff'
  ctx.fillRect(0, 0, w, h)
  const scale = Math.max(w / image.width, h / image.height)
  const sw = w / scale
  const sh = h / scale
  const sx = (image.width - sw) / 2
  const sy = (image.height - sh) / 2
  ctx.imageSmoothingQuality = 'high'
  ctx.drawImage(image, sx, sy, sw, sh, 0, 0, w, h)
  const { data } = ctx.getImageData(0, 0, w, h)
  return ditherLuminance(rgbaToLuminance(data, w, h), w, h)
}

/** Render a layout to a 1-bit bitmap: line work thresholded, art dithered, OR-composed. */
export function renderLayout(layout: Layout, art: readonly (ImageBitmap | null)[] = []): Bitmap {
  const { width, height } = { width: PRINT_WIDTH, height: Math.max(1, layout.height) }
  const { ctx } = makeCanvas(width, height)
  ctx.fillStyle = '#fff'
  ctx.fillRect(0, 0, width, height)
  drawLineOps(ctx, layout.ops)
  const { data } = ctx.getImageData(0, 0, width, height)
  const out = thresholdBitmap(rgbaToLuminance(data, width, height), width, height, TEXT_THRESHOLD)
  for (const op of layout.ops) {
    if (op.kind === 'bitmap') overlayBitmap(out, op.bitmap, op.x, op.y)
    if (op.kind === 'art') {
      const image = art[op.slot]
      if (image) overlayBitmap(out, ditherArt(image, op.w, op.h), op.x, op.y)
    }
  }
  return out
}

/** Draw a 1-bit bitmap onto a canvas (black on white) — the live preview of the raster. */
export function paintBitmap(canvas: HTMLCanvasElement, bitmap: Bitmap): void {
  canvas.width = bitmap.width
  canvas.height = bitmap.height
  const ctx = canvas.getContext('2d')
  if (!ctx) return
  const image = ctx.createImageData(bitmap.width, bitmap.height)
  for (let i = 0; i < bitmap.bits.length; i++) {
    const v = bitmap.bits[i] ? 0 : 255
    const o = i * 4
    image.data[o] = v
    image.data[o + 1] = v
    image.data[o + 2] = v
    image.data[o + 3] = 255
  }
  ctx.putImageData(image, 0, 0)
}

// ---------- Art ----------

/** Fetch and decode one art crop, or null on any failure (the print goes text-only there). */
export async function loadArt(game: string, source: ArtSource): Promise<ImageBitmap | null> {
  try {
    const response = await fetch(cardImageUrl(game, source.cardId, 'art_crop', source.face))
    if (!response.ok) return null
    return await createImageBitmap(await response.blob())
  } catch {
    return null
  }
}

// ---------- Whole prints ----------

/** A finished print: the wire raster, its unpacked bitmap (for the preview) and notes. */
export interface RenderedPrint {
  raster: PackedRaster
  bitmap: Bitmap
  title: string
  /** Set for a card: which size step it fit at. */
  preset?: LayoutPreset['name']
  /** Art slots that failed to load (printed text-only there). */
  missingArt: number
}

function finish(bitmap: Bitmap): { raster: PackedRaster; bitmap: Bitmap } {
  const trimmed = trimTrailingWhiteRows(bitmap, BOTTOM_MARGIN)
  return { raster: packBitmap(trimmed), bitmap: trimmed }
}

/**
 * Render a card to its print raster. Throws a `RasterSizeError` (a `PrintTooLongError`) when the
 * card won't fit one strip even at the compact size — never truncates.
 */
export async function renderCardPrint(game: string, card: PrintableCard): Promise<RenderedPrint> {
  const plan = cardPrintPlan(card)
  const [, images] = await Promise.all([
    ensurePrintFonts(),
    Promise.all(plan.art.map((source) => loadArt(game, source))),
  ])
  try {
    const { ctx } = makeCanvas(1, 1)
    const aspects = images.map((image) => (image ? image.width / image.height : null))
    const layout = fitCardLayout(plan, canvasMeasurer(ctx), aspects)
    return {
      ...finish(renderLayout(layout, images)),
      title: plan.title,
      preset: layout.preset.name,
      missingArt: images.filter((image) => image === null).length,
    }
  } finally {
    for (const image of images) image?.close()
  }
}

/** Render the management page's test print. */
export async function renderTestPrint(info: TestPrintInfo): Promise<RenderedPrint> {
  await ensurePrintFonts()
  const { ctx } = makeCanvas(1, 1)
  const layout = layoutTestPrint(canvasMeasurer(ctx), info)
  return { ...finish(renderLayout(layout)), title: 'Test print', missingArt: 0 }
}
