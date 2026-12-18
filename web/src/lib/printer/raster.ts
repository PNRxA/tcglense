// The thermal printer's wire raster (see the printer contract): 1 bit per pixel, row-major,
// MSB = leftmost pixel, 1 = black (burn), 0 = white. Exactly 384 dots wide (48 bytes per row —
// 48 mm at 203 dpi on 58 mm paper) and 1–1600 rows tall, so `size == 48 × height` — byte for
// byte the payload of ESC/POS `GS v 0`.
//
// Everything here is pure (typed arrays in, typed arrays out) so it runs under vitest without
// a DOM; the canvas adapter (`canvas.ts`) is the only part that touches pixels on screen.

/** Printable width in dots. */
export const PRINT_WIDTH = 384
/** Packed bytes per raster row (`PRINT_WIDTH / 8`). */
export const BYTES_PER_ROW = PRINT_WIDTH / 8
/** The tallest raster the API accepts (≈ 200 mm of paper). */
export const MAX_PRINT_ROWS = 1600

/**
 * An unpacked 1-bit image: one byte per pixel, `1` = black, `0` = white. The working format
 * every renderer step produces and composes (OR-ing two bitmaps layers them).
 */
export interface Bitmap {
  width: number
  height: number
  bits: Uint8Array
}

/** The packed wire raster, ready to base64 and enqueue. */
export interface PackedRaster {
  width: number
  height: number
  bytes: Uint8Array
}

/** A raster that can't be sent as-is (wrong width, empty, or taller than the printer takes). */
export class RasterSizeError extends Error {
  constructor(message: string) {
    super(message)
    this.name = 'RasterSizeError'
  }
}

/** A blank (all-white) bitmap. */
export function blankBitmap(width: number, height: number): Bitmap {
  return { width, height, bits: new Uint8Array(width * height) }
}

/** Throw a {@link RasterSizeError} unless `width × height` is a raster the API accepts. */
export function validateRasterSize(width: number, height: number): void {
  if (width !== PRINT_WIDTH) {
    throw new RasterSizeError(`A print must be exactly ${PRINT_WIDTH} dots wide (got ${width}).`)
  }
  if (!Number.isInteger(height) || height < 1) {
    throw new RasterSizeError('A print needs at least one row.')
  }
  if (height > MAX_PRINT_ROWS) {
    throw new RasterSizeError(
      `This print is ${height} rows tall; the printer takes at most ${MAX_PRINT_ROWS}.`,
    )
  }
}

/** Pack a bitmap into the wire format (MSB = leftmost, 1 = black). Validates the size first. */
export function packBitmap(bitmap: Bitmap): PackedRaster {
  const { width, height, bits } = bitmap
  validateRasterSize(width, height)
  const bytes = new Uint8Array(BYTES_PER_ROW * height)
  for (let y = 0; y < height; y++) {
    const rowIn = y * width
    const rowOut = y * BYTES_PER_ROW
    for (let x = 0; x < width; x++) {
      if (bits[rowIn + x]) {
        const index = rowOut + (x >> 3)
        bytes[index] = (bytes[index] ?? 0) | (0x80 >> (x & 7))
      }
    }
  }
  return { width, height, bytes }
}

/** Unpack a wire raster back into a bitmap — the preview renders exactly what will print. */
export function unpackRaster(raster: PackedRaster): Bitmap {
  const { width, height, bytes } = raster
  const bits = new Uint8Array(width * height)
  const rowBytes = width / 8
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      const byte = bytes[y * rowBytes + (x >> 3)] ?? 0
      bits[y * width + x] = (byte >> (7 - (x & 7))) & 1
    }
  }
  return { width, height, bits }
}

/**
 * Drop trailing all-white rows (paper the printer would feed blank), keeping `margin` white rows
 * below the last ink so the tear-off doesn't clip it. Never returns fewer than one row.
 */
export function trimTrailingWhiteRows(bitmap: Bitmap, margin = 0): Bitmap {
  const { width, height, bits } = bitmap
  let last = -1
  for (let y = height - 1; y >= 0 && last < 0; y--) {
    const row = bits.subarray(y * width, (y + 1) * width)
    if (row.some((bit) => bit !== 0)) last = y
  }
  const newHeight = Math.max(1, Math.min(height, last + 1 + margin))
  if (newHeight === height) return bitmap
  return { width, height: newHeight, bits: bits.slice(0, width * newHeight) }
}

/**
 * Per-pixel luminance (0 = black … 255 = white) of an RGBA buffer, alpha composited over white
 * paper (a transparent pixel prints nothing). Rec. 709 weights.
 */
export function rgbaToLuminance(rgba: ArrayLike<number>, width: number, height: number) {
  const out = new Float32Array(width * height)
  for (let i = 0; i < out.length; i++) {
    const o = i * 4
    const alpha = (rgba[o + 3] ?? 255) / 255
    const lum =
      0.2126 * (rgba[o] ?? 255) + 0.7152 * (rgba[o + 1] ?? 255) + 0.0722 * (rgba[o + 2] ?? 255)
    out[i] = lum * alpha + 255 * (1 - alpha)
  }
  return out
}

/**
 * Plain threshold — for text and line art, which must stay crisp (dithering anti-aliased glyph
 * edges turns them into fuzz). `threshold` is the luminance at or below which a dot burns.
 */
export function thresholdBitmap(
  luminance: ArrayLike<number>,
  width: number,
  height: number,
  threshold = 140,
): Bitmap {
  const bits = new Uint8Array(width * height)
  for (let i = 0; i < bits.length; i++) bits[i] = (luminance[i] ?? 255) <= threshold ? 1 : 0
  return { width, height, bits }
}

/** Layer `source` onto `target` (OR: any black wins) at row offset `top`, column `left`. */
export function overlayBitmap(target: Bitmap, source: Bitmap, left = 0, top = 0): void {
  for (let y = 0; y < source.height; y++) {
    const ty = y + top
    if (ty < 0 || ty >= target.height) continue
    for (let x = 0; x < source.width; x++) {
      const tx = x + left
      if (tx < 0 || tx >= target.width) continue
      if (source.bits[y * source.width + x]) target.bits[ty * target.width + tx] = 1
    }
  }
}

/** Standard (RFC 4648, padded) base64 of the packed bytes — the job body's `raster` field. */
export function encodeBase64(bytes: Uint8Array): string {
  let binary = ''
  const CHUNK = 0x8000
  for (let i = 0; i < bytes.length; i += CHUNK) {
    binary += String.fromCharCode(...bytes.subarray(i, i + CHUNK))
  }
  return btoa(binary)
}
