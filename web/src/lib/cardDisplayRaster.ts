import type { CardDisplayPreview } from '@/lib/api'
import { decodeBase64, type GrayImage } from '@/lib/grayImage'

// A card display's raster, as the preview route sends it — exactly the device's bytes: the
// panel's native scan order, 1 or 2 bits per pixel, rows padded to whole bytes, the most
// significant bits = the leftmost pixel, values are darkness (0 = white, 1 or 3 = black). The
// server turned the upright card clockwise by `rotation` to make it; this turns it back.

/** Decode a preview into the upright greyscale image. Throws when the bytes don't match the
 *  declared size (the server never sends such a raster). */
export function uprightDisplayImage(preview: CardDisplayPreview): GrayImage {
  const { width, height, bits, rotation } = preview
  const bytes = decodeBase64(preview.raster)
  const rowBytes = Math.ceil((width * bits) / 8)
  if (bytes.length !== rowBytes * height) {
    throw new Error(`Raster size mismatch: ${bytes.length} bytes for ${width} × ${height}.`)
  }
  const black = (1 << bits) - 1
  /** The native pixel's grey, 0 = black. */
  const grayAt = (x: number, y: number) => {
    const bit = x * bits
    const byte = bytes[y * rowBytes + (bit >> 3)] ?? 0
    const darkness = (byte >> (8 - bits - (bit & 7))) & black
    return Math.round(255 * (1 - darkness / black))
  }

  const quarterTurn = rotation === 90 || rotation === 270
  const uprightWidth = quarterTurn ? height : width
  const uprightHeight = quarterTurn ? width : height
  const gray = new Uint8Array(uprightWidth * uprightHeight)
  for (let y = 0; y < uprightHeight; y++) {
    for (let x = 0; x < uprightWidth; x++) {
      // Where the clockwise turn put the upright pixel (x, y).
      let value: number
      if (rotation === 90) value = grayAt(width - 1 - y, x)
      else if (rotation === 180) value = grayAt(width - 1 - x, height - 1 - y)
      else if (rotation === 270) value = grayAt(y, height - 1 - x)
      else value = grayAt(x, y)
      gray[y * uprightWidth + x] = value
    }
  }
  return { width: uprightWidth, height: uprightHeight, gray }
}
