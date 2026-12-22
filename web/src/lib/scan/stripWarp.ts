// Warping one small region of the card straight from the full-resolution video frame.
//
// Detection and the fingerprint crop work on a frame capped at ~1000 px, which is plenty
// for a perceptual hash but starves the set/collector line: on a 1080p landscape camera a
// card is ~680 px wide natively and only ~350 px wide in the capped frame, and that line's
// digits are then 5-6 px tall. So the strips that carry tiny print (the OCR line, the foil
// star) are sampled from the native frame with the same normalised quad instead. Only the
// strip's own bounding box is ever read back, so the cost stays a few hundred kilobytes
// however large the camera frame is.
//
// Pure geometry + pixels: the caller supplies the pixel reader, so this unit-tests (and
// benchmarks in Node) without a canvas.

import { solveHomography, warpToRect, type Quad } from './detect'
import { CARD_ASPECT, type FractionalRect } from './regions'

/** A frame whose pixels can be read back a rectangle at a time (a canvas, in the app). */
export interface PixelSource {
  width: number
  height: number
  read: (x: number, y: number, width: number, height: number) => Uint8ClampedArray
}

/** RGBA pixels with their size — structurally an `ImageData`, minus the DOM. */
export interface Pixels {
  data: Uint8ClampedArray<ArrayBuffer>
  width: number
  height: number
}

/** The same card held upside down: the detector labels corners by where they sit in the
 * frame, so a 180° turn is the same outline starting from the opposite corner. */
export function flipQuad(quad: Quad): Quad {
  return [quad[2], quad[3], quad[0], quad[1]]
}

/** The corners of a fractional card region inside a perspective-projected card. A region
 * of a plane under a homography is the same homography restricted, so warping this sub-quad
 * gives exactly the pixels the full-card warp would have put there. */
export function regionQuad(quad: Quad, region: FractionalRect): Quad | null {
  const unit: Quad = [
    { x: 0, y: 0 },
    { x: 1, y: 0 },
    { x: 1, y: 1 },
    { x: 0, y: 1 },
  ]
  const h = solveHomography(unit, quad)
  if (!h) return null
  return unit.map(({ x, y }) => {
    const u = region.left + x * region.width
    const v = region.top + y * region.height
    const w = h[6]! * u + h[7]! * v + 1
    return { x: (h[0]! * u + h[1]! * v + h[2]!) / w, y: (h[3]! * u + h[4]! * v + h[5]!) / w }
  }) as Quad
}

/** Warp `region` of the card outlined by the NORMALISED `quad` to an upright strip, at the
 * scale a `cardWidth`-pixel-wide card crop would have. Null when the geometry is degenerate
 * or the strip lies outside the frame. */
export function warpCardRegion(
  source: PixelSource,
  quad: Quad,
  region: FractionalRect,
  cardWidth: number,
): Pixels | null {
  const corners = regionQuad(
    quad.map((p) => ({ x: p.x * source.width, y: p.y * source.height })) as Quad,
    region,
  )
  if (!corners || corners.some((p) => !Number.isFinite(p.x) || !Number.isFinite(p.y))) return null

  // One pixel of margin so bilinear sampling at the strip's edge has its neighbour.
  const xs = corners.map((p) => p.x)
  const ys = corners.map((p) => p.y)
  const left = Math.max(0, Math.floor(Math.min(...xs)) - 1)
  const top = Math.max(0, Math.floor(Math.min(...ys)) - 1)
  const right = Math.min(source.width, Math.ceil(Math.max(...xs)) + 2)
  const bottom = Math.min(source.height, Math.ceil(Math.max(...ys)) + 2)
  if (right - left < 2 || bottom - top < 2) return null

  const width = Math.max(1, Math.round(region.width * cardWidth))
  const height = Math.max(1, Math.round((region.height * cardWidth) / CARD_ASPECT))
  const data = warpToRect(
    source.read(left, top, right - left, bottom - top),
    right - left,
    bottom - top,
    corners.map((p) => ({ x: p.x - left, y: p.y - top })) as Quad,
    width,
    height,
  )
  // `warpToRect` always allocates its own plain ArrayBuffer; its type just doesn't say so.
  return { data: data as Uint8ClampedArray<ArrayBuffer>, width, height }
}
