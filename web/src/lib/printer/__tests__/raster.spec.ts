import { describe, expect, it } from 'vitest'
import {
  BYTES_PER_ROW,
  MAX_PRINT_ROWS,
  PRINT_WIDTH,
  RasterSizeError,
  blankBitmap,
  encodeBase64,
  overlayBitmap,
  packBitmap,
  rgbaToLuminance,
  thresholdBitmap,
  trimTrailingWhiteRows,
  unpackRaster,
  validateRasterSize,
} from '../raster'

describe('packBitmap', () => {
  it('packs MSB-first with 1 = black, 48 bytes per row', () => {
    const bitmap = blankBitmap(PRINT_WIDTH, 2)
    bitmap.bits[0] = 1 // row 0, leftmost dot
    bitmap.bits[7] = 1 // row 0, eighth dot (LSB of byte 0)
    bitmap.bits[8] = 1 // row 0, ninth dot (MSB of byte 1)
    bitmap.bits[PRINT_WIDTH + PRINT_WIDTH - 1] = 1 // row 1, rightmost dot
    const { bytes, height, width } = packBitmap(bitmap)
    expect(width).toBe(384)
    expect(height).toBe(2)
    expect(bytes.length).toBe(BYTES_PER_ROW * 2)
    expect(bytes[0]).toBe(0b1000_0001)
    expect(bytes[1]).toBe(0b1000_0000)
    expect(bytes[BYTES_PER_ROW + BYTES_PER_ROW - 1]).toBe(0b0000_0001)
    expect(bytes.filter((b) => b !== 0).length).toBe(3)
  })

  it('round-trips through unpackRaster', () => {
    const bitmap = blankBitmap(PRINT_WIDTH, 5)
    for (let i = 0; i < bitmap.bits.length; i += 7) bitmap.bits[i] = 1
    expect(Array.from(unpackRaster(packBitmap(bitmap)).bits)).toEqual(Array.from(bitmap.bits))
  })

  it('refuses a wrong width, an empty raster and one taller than the printer takes', () => {
    expect(() => packBitmap(blankBitmap(380, 10))).toThrow(RasterSizeError)
    expect(() => validateRasterSize(PRINT_WIDTH, 0)).toThrow(RasterSizeError)
    expect(() => validateRasterSize(PRINT_WIDTH, MAX_PRINT_ROWS + 1)).toThrow(/at most 1600/)
    expect(() => validateRasterSize(PRINT_WIDTH, MAX_PRINT_ROWS)).not.toThrow()
    expect(() => validateRasterSize(PRINT_WIDTH, 1)).not.toThrow()
  })
})

describe('trimTrailingWhiteRows', () => {
  it('drops blank rows below the last ink, keeping the requested margin', () => {
    const bitmap = blankBitmap(PRINT_WIDTH, 100)
    bitmap.bits[19 * PRINT_WIDTH + 3] = 1
    expect(trimTrailingWhiteRows(bitmap).height).toBe(20)
    expect(trimTrailingWhiteRows(bitmap, 5).height).toBe(25)
    expect(trimTrailingWhiteRows(bitmap, 500).height).toBe(100)
  })

  it('never returns fewer than one row', () => {
    expect(trimTrailingWhiteRows(blankBitmap(PRINT_WIDTH, 10)).height).toBe(1)
  })
})

describe('luminance and threshold', () => {
  it('composites transparent pixels over white paper', () => {
    const lum = rgbaToLuminance([0, 0, 0, 0, 0, 0, 0, 255, 255, 255, 255, 255], 3, 1)
    expect(Array.from(lum).map(Math.round)).toEqual([255, 0, 255])
  })

  it('thresholds dark pixels to black', () => {
    const { bits } = thresholdBitmap([0, 100, 140, 141, 255], 5, 1, 140)
    expect(Array.from(bits)).toEqual([1, 1, 1, 0, 0])
  })
})

describe('overlayBitmap', () => {
  it('ORs the source in at an offset and clips at the edges', () => {
    const target = blankBitmap(4, 2)
    const source = { width: 2, height: 2, bits: Uint8Array.from([1, 0, 1, 1]) }
    overlayBitmap(target, source, 3, 1)
    expect(Array.from(target.bits)).toEqual([0, 0, 0, 0, 0, 0, 0, 1])
  })
})

describe('encodeBase64', () => {
  it('is standard padded base64', () => {
    expect(encodeBase64(Uint8Array.from([0xff, 0x00, 0x80]))).toBe('/wCA')
    expect(encodeBase64(Uint8Array.from([1]))).toBe('AQ==')
  })

  it('handles a full-size raster without blowing the call stack', () => {
    const bytes = new Uint8Array(BYTES_PER_ROW * MAX_PRINT_ROWS).fill(0xaa)
    const encoded = encodeBase64(bytes)
    expect(encoded.length).toBe(Math.ceil(bytes.length / 3) * 4)
    expect(atob(encoded).charCodeAt(bytes.length - 1)).toBe(0xaa)
  })
})
