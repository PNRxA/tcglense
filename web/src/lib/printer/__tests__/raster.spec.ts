import { describe, expect, it } from 'vitest'
import { BYTES_PER_ROW, PRINT_WIDTH, decodeBase64, unpackRaster } from '../raster'

function b64(bytes: Uint8Array): string {
  return btoa(String.fromCharCode(...bytes))
}

describe('unpackRaster', () => {
  it('reads MSB-first with 1 = black, 48 bytes per row', () => {
    const bytes = new Uint8Array(BYTES_PER_ROW * 2)
    bytes[0] = 0b1000_0001
    bytes[1] = 0b1000_0000
    bytes[BYTES_PER_ROW * 2 - 1] = 0b0000_0001
    const bitmap = unpackRaster({ width: PRINT_WIDTH, height: 2, raster: b64(bytes) })
    expect(bitmap.width).toBe(384)
    expect(bitmap.height).toBe(2)
    const black = [...bitmap.bits.keys()].filter((i) => bitmap.bits[i] === 1)
    expect(black).toEqual([0, 7, 8, PRINT_WIDTH * 2 - 1])
  })

  it('refuses bytes that do not match the declared size', () => {
    const bytes = new Uint8Array(BYTES_PER_ROW)
    expect(() => unpackRaster({ width: PRINT_WIDTH, height: 2, raster: b64(bytes) })).toThrow(
      /size mismatch/,
    )
  })
})

describe('decodeBase64', () => {
  it('decodes standard padded base64', () => {
    expect([...decodeBase64('AP8B')]).toEqual([0, 255, 1])
  })
})
