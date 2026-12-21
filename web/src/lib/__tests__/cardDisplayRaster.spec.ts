import { describe, expect, it } from 'vitest'
import type { CardDisplayPreview } from '@/lib/api'
import { uprightDisplayImage } from '@/lib/cardDisplayRaster'

/** Pack native darkness rows the way the server does: MSB first, each row zero-padded. */
function pack(rows: number[][], bits: number): string {
  let binary = ''
  for (const row of rows) {
    const bytes = new Uint8Array(Math.ceil((row.length * bits) / 8))
    row.forEach((value, x) => {
      const bit = x * bits
      bytes[bit >> 3]! |= value << (8 - bits - (bit & 7))
    })
    binary += String.fromCharCode(...bytes)
  }
  return btoa(binary)
}

function preview(rows: number[][], bits: number, rotation: number): CardDisplayPreview {
  const width = rows[0]!.length
  const height = rows.length
  const quarter = rotation % 180 !== 0
  return {
    width,
    height,
    bits,
    rotation,
    upright_width: quarter ? height : width,
    upright_height: quarter ? width : height,
    raster: pack(rows, bits),
  }
}

// The server's own rotation fixture (`render/rotate.rs`), in the four 2-bit greys:
// upright 3 0 1 / 2 3 0, and that turned clockwise into each native scan order.
const UPRIGHT = [3, 0, 1, 2, 3, 0]
const NATIVE: [number, number[][]][] = [
  [
    0,
    [
      [3, 0, 1],
      [2, 3, 0],
    ],
  ],
  [
    90,
    [
      [2, 3],
      [3, 0],
      [0, 1],
    ],
  ],
  [
    180,
    [
      [0, 3, 2],
      [1, 0, 3],
    ],
  ],
  [
    270,
    [
      [1, 0],
      [0, 3],
      [3, 2],
    ],
  ],
]

describe('uprightDisplayImage', () => {
  it.each(NATIVE)('turns a 2-bit raster back upright from %i degrees', (rotation, rows) => {
    const wire = preview(rows, 2, rotation)
    const image = uprightDisplayImage(wire)
    expect([image.width, image.height]).toEqual([3, 2])
    expect([image.width, image.height]).toEqual([wire.upright_width, wire.upright_height])
    expect([...image.gray]).toEqual(UPRIGHT.map((darkness) => 255 - darkness * 85))
  })

  it.each(NATIVE)('turns a 1-bit raster back upright from %i degrees', (rotation, rows) => {
    const oneBit = rows.map((row) => row.map((value) => value >> 1))
    const image = uprightDisplayImage(preview(oneBit, 1, rotation))
    expect([image.width, image.height]).toEqual([3, 2])
    expect([...image.gray]).toEqual(UPRIGHT.map((darkness) => (darkness >> 1 ? 0 : 255)))
  })

  it('skips the padding of rows that do not fill their last byte', () => {
    const row = [1, 0, 0, 0, 0, 0, 0, 0, 0, 1] // 10 px = 2 bytes a row
    const image = uprightDisplayImage(preview([row, [...row].reverse(), row], 1, 0))
    expect(image.width).toBe(10)
    expect(Array.from(image.gray.slice(20))).toEqual(row.map((bit) => (bit ? 0 : 255)))
    const wide = [3, 0, 0, 1, 2] // 5 px at 2 bits = 2 bytes a row
    const grey = uprightDisplayImage(preview([wide, wide], 2, 0))
    expect(Array.from(grey.gray.slice(5))).toEqual([0, 255, 255, 170, 85])
  })

  it('refuses bytes that do not match the declared size', () => {
    expect(() =>
      uprightDisplayImage({ ...preview([[1, 0]], 1, 0), height: 2, upright_height: 2 }),
    ).toThrow(/size mismatch/)
  })
})
