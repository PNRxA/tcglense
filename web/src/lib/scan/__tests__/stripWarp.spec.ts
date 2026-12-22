import { describe, expect, it, vi } from 'vitest'
import { warpToRect, type Quad } from '../detect'
import { SET_REGION } from '../regions'
import { flipQuad, regionQuad, warpCardRegion, type PixelSource } from '../stripWarp'

const W = 640
const H = 480
/** A smooth gradient, so tiny sampling differences stay tiny in value. */
const pixels = new Uint8ClampedArray(W * H * 4)
for (let y = 0; y < H; y++) {
  for (let x = 0; x < W; x++) pixels.set([(x * 255) / W, (y * 255) / H, 90, 255], (y * W + x) * 4)
}
const read = vi.fn<PixelSource['read']>((x, y, w, h) => {
  const out = new Uint8ClampedArray(w * h * 4)
  for (let row = 0; row < h; row++) {
    const start = ((y + row) * W + x) * 4
    out.set(pixels.subarray(start, start + w * 4), row * w * 4)
  }
  return out
})
const source: PixelSource = { width: W, height: H, read }
/** A card seen in perspective, in frame pixels. */
const card: Quad = [
  { x: 180, y: 60 },
  { x: 420, y: 80 },
  { x: 450, y: 420 },
  { x: 150, y: 400 },
]
const normalised = card.map((p) => ({ x: p.x / W, y: p.y / H })) as Quad

describe('regionQuad', () => {
  it('returns the card itself for the whole card', () => {
    regionQuad(card, { left: 0, top: 0, width: 1, height: 1 })!.forEach((p, i) => {
      expect(p.x).toBeCloseTo(card[i]!.x, 6)
      expect(p.y).toBeCloseTo(card[i]!.y, 6)
    })
  })
})

describe('warpCardRegion', () => {
  it('matches the same region of a full-card warp, reading only its own neighbourhood', () => {
    read.mockClear()
    const strip = warpCardRegion(source, normalised, SET_REGION, 610)!
    const full = warpToRect(pixels, W, H, card, 610, 850)
    const left = 0.028 * 610
    const top = 0.9 * 850
    for (const [x, y] of [
      [3, 3],
      [180, 40],
      [360, 70],
    ] as const) {
      const at = (Math.round(top + y) * 610 + Math.round(left + x)) * 4
      for (let c = 0; c < 3; c++) {
        expect(Math.abs(strip.data[(y * strip.width + x) * 4 + c]! - full[at + c]!)).toBeLessThan(3)
      }
    }
    const [, , w, h] = read.mock.calls[0]!
    expect(w * h).toBeLessThan((W * H) / 10)
  })

  it('reads the opposite end of the card once the quad is flipped', () => {
    const upright = warpCardRegion(source, normalised, SET_REGION, 610)!
    const turned = warpCardRegion(source, flipQuad(normalised), SET_REGION, 610)!
    const green = (strip: typeof upright) => strip.data[1]!
    expect(green(upright)).toBeGreaterThan(180) // near the bottom of the frame
    expect(green(turned)).toBeLessThan(75) // near the top
  })

  it('gives up on geometry outside the frame', () => {
    const outside = normalised.map((p) => ({ x: p.x + 2, y: p.y })) as Quad
    expect(warpCardRegion(source, outside, SET_REGION, 610)).toBeNull()
  })
})
