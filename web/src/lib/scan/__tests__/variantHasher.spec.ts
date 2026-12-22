import { describe, expect, it, vi } from 'vitest'
import type { Quad } from '../detect'
import { hamming } from '../phash'
import { flipQuad } from '../stripWarp'
import { hashFrame, VARIANTS_PER_FRAME } from '../variantHasher'

const W = 500
const H = 700

/** A frame filled with blobs; `at` can warp where each pixel reads its content from. */
function frameOf(at: (x: number, y: number) => [number, number] = (x, y) => [x, y]) {
  const data = new Uint8ClampedArray(W * H * 4)
  for (let y = 0; y < H; y++) {
    for (let x = 0; x < W; x++) {
      const [u, v] = at(x, y)
      const level =
        128 + 50 * Math.sin(u / 23) * Math.cos(v / 31) + 45 * Math.sin((u + 2 * v) / 57) + v / 20
      data.set([level, level * 0.9, level * 0.7, 255], (y * W + x) * 4)
    }
  }
  return { data, width: W, height: H }
}
const quad: Quad = [
  { x: 0.2, y: 0.15 },
  { x: 0.8, y: 0.15 },
  { x: 0.8, y: 0.75 },
  { x: 0.2, y: 0.75 },
]
const closest = (hashes: Uint8Array[], to: Uint8Array) =>
  Math.min(...hashes.map((h) => hamming(h, to)))

describe('hashFrame', () => {
  it('yields one fingerprint per variant and way up, two frames of which fit one request', () => {
    const hashes = hashFrame(frameOf(), quad)!
    expect(hashes.upright).toHaveLength(VARIANTS_PER_FRAME)
    expect(hashes.flipped).toHaveLength(VARIANTS_PER_FRAME)
    expect(2 * 2 * VARIANTS_PER_FRAME).toBeLessThanOrEqual(64)
  })

  it('hashes the far end first exactly as if the card were lying the other way', () => {
    const upright = hashFrame(frameOf(), quad)!
    const turned = hashFrame(frameOf(), flipQuad(quad))!
    // Sampling from the opposite corner rounds a few pixels differently, nothing more.
    upright.flipped.forEach((h, i) => expect(hamming(h, turned.upright[i]!)).toBeLessThan(6))
    expect(hamming(upright.plain[1], turned.plain[0])).toBeLessThan(6)
    expect(hamming(upright.plain[0], upright.plain[1])).toBeGreaterThan(60)
  })

  it('also hashes the best-framed variants plain, both ways up', () => {
    const { plain, printing } = hashFrame(frameOf(), quad)!
    expect(printing).toHaveLength(4)
    expect(printing.slice(0, 2)).toEqual([...plain])
    // The other pair is the 2.5% inset: the plain hash of an outline drawn that much tighter.
    const inset = quad.map((p) => ({
      x: p.x + (0.5 - p.x) * 0.05,
      y: p.y + (0.45 - p.y) * 0.05,
    })) as Quad
    const tighter = hashFrame(frameOf(), inset)!.plain
    expect(hamming(printing[2]!, tighter[0])).toBeLessThan(6)
    expect(hamming(printing[3]!, tighter[1])).toBeLessThan(6)
  })

  it('undoes a small rotation the outline missed', () => {
    const reference = hashFrame(frameOf(), quad)!.upright[0]!
    // The picture turned 3° about the outline's centre, the outline left as it was.
    const a = (3 * Math.PI) / 180
    const [cx, cy] = [0.5 * W, 0.45 * H]
    const rotated = frameOf((x, y) => [
      cx + (x - cx) * Math.cos(a) - (y - cy) * Math.sin(a),
      cy + (x - cx) * Math.sin(a) + (y - cy) * Math.cos(a),
    ])
    const hashes = hashFrame(rotated, quad)!
    expect(closest(hashes.upright, reference)).toBeLessThan(30)
    expect(hamming(hashes.upright[0]!, reference)).toBeGreaterThan(
      closest(hashes.upright, reference) + 30,
    )
  })

  it('reads real pixels outside the outline', () => {
    // An outline 2.5% inside the card on every side is undone by the outward inset.
    const reference = hashFrame(frameOf(), quad)!.upright[0]!
    const shrink = 0.025 / 1.05
    const inner = quad.map((p) => ({
      x: p.x + (0.5 - p.x) * 2 * shrink,
      y: p.y + (0.45 - p.y) * 2 * shrink,
    })) as Quad
    expect(closest(hashFrame(frameOf(), inner)!.upright, reference)).toBeLessThan(6)
  })

  it('stops at a refused first hash, and gives up on a collapsed outline', () => {
    const accept = vi.fn<(plain: Uint8Array) => boolean>(() => false)
    expect(hashFrame(frameOf(), quad, accept)).toBeNull()
    expect(accept).toHaveBeenCalledTimes(1)
    const point = { x: 0.5, y: 0.5 }
    expect(hashFrame(frameOf(), [point, point, point, point])).toBeNull()
  })
})
