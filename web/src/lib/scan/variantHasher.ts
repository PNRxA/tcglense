// The fingerprints one video frame contributes to a match query.
//
// A hand-held scan has residual rotation and small framing error even after detection, and
// pHash is very sensitive to both, so each frame is hashed over a grid of rotation × inset
// (zoom) corrections of the detected outline; the server scores a card on the closest few.
// Every variant is sampled straight from the frame, not from an already cropped card: a
// variant that reaches past the outline (a rotated corner, a negative inset) then sees the
// real pixels there, instead of black wedges that belong to no card.
//
// Pure pixels and geometry — no canvas — so what the app sends can be measured in Node.

import { solveHomography, toGray, type Quad } from './detect'
import { equalizeGrid } from './equalizeGrid'
import { hashGrid, lumaGrid } from './phash'
import { CARD_ASPECT } from './regions'

/** Size of the deskewed card each variant is sampled at. Half the size of the crop the hash
 * was first computed on: it is averaged down to 32×32 anyway. */
const CROP_W = 305
const CROP_H = 425

/** The corrections, as [inset, rotation°]. An inset trims that fraction off every side; a
 * negative one reaches outside the outline, for a quad that landed inside the card's edge.
 * The untouched outline is first, so `upright[0]` is the frame's canonical hash. */
const VARIANTS: readonly (readonly [inset: number, degrees: number])[] = [
  ...[0, -0.025, 0.025, 0.05].flatMap((inset) =>
    [0, -3, 3].map((degrees) => [inset, degrees] as const),
  ),
  [0.075, 0],
  [0.1, 0],
]

/** The unrotated corrections also hashed plain, to tell a card's printings apart. Measured, these
 * two do as well as the whole grid would. */
const PRINTING_INSETS: readonly number[] = [0, 0.025]

/** Fingerprints per frame and way up. */
export const VARIANTS_PER_FRAME = VARIANTS.length

export interface FrameHashes {
  /** Query fingerprints of the card as it lies, the unmodified outline first. */
  upright: Uint8Array[]
  /** The same for the card turned 180°. */
  flipped: Uint8Array[]
  /** The unmodified outline's plain pHash each way up, without the query's contrast
   * equalisation — for comparing one camera picture with another. */
  plain: readonly [upright: Uint8Array, flipped: Uint8Array]
  /** Plain pHashes of the best-framed variants, both ways up: the equalised ones find the
   * card, but wash out the faint differences between its printings. */
  printing: Uint8Array[]
}

/** Any frame of RGBA pixels (an `ImageData`). */
interface Frame {
  data: Uint8ClampedArray
  width: number
  height: number
}

/** Hash the card outlined by the NORMALISED `quad`, under every variant and both ways up.
 * `accept` judges the plain upright hash first: refusing it skips the rest and answers
 * null, as does degenerate geometry. */
export function hashFrame(
  frame: Frame,
  quad: Quad,
  accept?: (plain: Uint8Array) => boolean,
): FrameHashes | null {
  const { width, height } = frame
  const luma = toGray(frame.data, width, height)
  // Card coordinates are (0..CARD_ASPECT, 0..1), so a rotation there is a real rotation.
  const card: Quad = [
    { x: 0, y: 0 },
    { x: CARD_ASPECT, y: 0 },
    { x: CARD_ASPECT, y: 1 },
    { x: 0, y: 1 },
  ]
  const toFrame = solveHomography(
    card,
    quad.map((p) => ({ x: p.x * width, y: p.y * height })) as Quad,
  )
  if (!toFrame) return null

  const upright: Uint8Array[] = []
  const flipped: Uint8Array[] = []
  const printing: Uint8Array[] = []
  let plain: [Uint8Array, Uint8Array] | null = null
  for (const [inset, degrees] of VARIANTS) {
    const crop = sampleVariant(luma, width, height, toFrame, inset, degrees)
    const grid = lumaGrid(crop, CROP_W, CROP_H)
    if (!plain && accept && !accept(hashGrid(grid))) return null
    // Reversing a row-major plane is exactly a 180° turn. (Negating the odd DCT coefficients
    // would be cheaper but only approximate: the floor-partitioned downsample boxes aren't
    // symmetric unless the size is a multiple of 32.)
    const turned = lumaGrid(crop.reverse(), CROP_W, CROP_H)
    if (degrees === 0 && PRINTING_INSETS.includes(inset)) {
      const pair: [Uint8Array, Uint8Array] = [hashGrid(grid), hashGrid(turned)]
      plain ??= pair
      printing.push(...pair)
    }
    upright.push(hashGrid(equalizeGrid(grid)))
    flipped.push(hashGrid(equalizeGrid(turned)))
  }
  return plain && { upright, flipped, plain, printing }
}

/** Bilinearly sample one variant of the card out of the frame's luma plane. Positions past
 * the frame's edge repeat its nearest pixel. */
function sampleVariant(
  luma: Uint8Array,
  width: number,
  height: number,
  h: readonly number[],
  inset: number,
  degrees: number,
): Uint8Array {
  // Crop pixel (centre) → card point: rotate about the middle, then zoom into the inset.
  const zoom = 1 - 2 * inset
  const cos = Math.cos((-degrees * Math.PI) / 180)
  const sin = Math.sin((-degrees * Math.PI) / 180)
  const ax = (zoom * cos * CARD_ASPECT) / CROP_W
  const bx = (-zoom * sin) / CROP_H
  const ay = (zoom * sin * CARD_ASPECT) / CROP_W
  const by = (zoom * cos) / CROP_H
  const cx = CARD_ASPECT / 2 - (ax * CROP_W + bx * CROP_H) / 2
  const cy = 0.5 - (ay * CROP_W + by * CROP_H) / 2
  // … → frame pixel, so each step along a row is three additions.
  const step = [0, 1, 2].map((r) => h[r * 3]! * ax + h[r * 3 + 1]! * ay)
  const [stepX, stepY, stepW] = step as [number, number, number]

  const out = new Uint8Array(CROP_W * CROP_H)
  for (let row = 0; row < CROP_H; row++) {
    const u = ax * 0.5 + bx * (row + 0.5) + cx
    const v = ay * 0.5 + by * (row + 0.5) + cy
    let x = h[0]! * u + h[1]! * v + h[2]!
    let y = h[3]! * u + h[4]! * v + h[5]!
    let w = h[6]! * u + h[7]! * v + h[8]!
    for (let column = 0; column < CROP_W; column++) {
      const px = Math.min(width - 1, Math.max(0, x / w))
      const py = Math.min(height - 1, Math.max(0, y / w))
      const x0 = Math.floor(px)
      const y0 = Math.floor(py)
      const x1 = x0 + 1 < width ? x0 + 1 : x0
      const below = y0 + 1 < height ? width : 0
      const fx = px - x0
      const at = y0 * width
      const top = luma[at + x0]! * (1 - fx) + luma[at + x1]! * fx
      const bottom = luma[at + below + x0]! * (1 - fx) + luma[at + below + x1]! * fx
      out[row * CROP_W + column] = Math.round(top + (bottom - top) * (py - y0))
      x += stepX
      y += stepY
      w += stepW
    }
  }
  return out
}
