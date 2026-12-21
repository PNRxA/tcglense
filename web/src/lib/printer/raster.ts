// The thermal printer's wire raster, as the SPA receives it: the server renders every print
// (a card, its preview, the test print — `api/src/printers/render/`), so the browser only
// decodes a packed raster and paints it. 1 bit per pixel, row-major, MSB = leftmost pixel,
// 1 = black, exactly 384 dots (48 bytes) a row and `48 × height` bytes in all.
//
// Pure (typed arrays in and out) so it runs under vitest without a DOM; the canvas call is
// `lib/grayImage.ts`'s.

import { decodeBase64, type GrayImage } from '@/lib/grayImage'

/** Printable width in dots. */
export const PRINT_WIDTH = 384
/** Packed bytes per raster row (`PRINT_WIDTH / 8`). */
export const BYTES_PER_ROW = PRINT_WIDTH / 8

/** An unpacked 1-bit image: one byte per pixel, `1` = black, `0` = white. */
export interface Bitmap {
  width: number
  height: number
  bits: Uint8Array
}

/** A packed raster as the API sends it (`raster` is standard base64). */
export interface WireRaster {
  width: number
  height: number
  raster: string
}

/**
 * Unpack a wire raster into a bitmap. Throws when the bytes don't match the declared size
 * (the server never sends such a raster; a mismatch means something upstream is broken).
 */
export function unpackRaster(wire: WireRaster): Bitmap {
  const { width, height } = wire
  const bytes = decodeBase64(wire.raster)
  const rowBytes = width / 8
  if (!Number.isInteger(rowBytes) || bytes.length !== rowBytes * height) {
    throw new Error(`Raster size mismatch: ${bytes.length} bytes for ${width} × ${height}.`)
  }
  const bits = new Uint8Array(width * height)
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      const byte = bytes[y * rowBytes + (x >> 3)] ?? 0
      bits[y * width + x] = (byte >> (7 - (x & 7))) & 1
    }
  }
  return { width, height, bits }
}

/** A bitmap as the greyscale image the preview canvas paints (black dots on white paper). */
export function bitmapToGray({ width, height, bits }: Bitmap): GrayImage {
  return { width, height, gray: bits.map((bit) => (bit ? 0 : 255)) }
}
