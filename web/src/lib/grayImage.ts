// A greyscale image and the one canvas call that draws it — what a decoded device raster (a
// print, a card display's frame) becomes. The decoding is per device; this is the shared end.

/** One byte per pixel, row-major: 0 = black, 255 = white. */
export interface GrayImage {
  width: number
  height: number
  gray: Uint8Array
}

/** Standard (RFC 4648) base64 to bytes. */
export function decodeBase64(value: string): Uint8Array {
  const binary = atob(value)
  const bytes = new Uint8Array(binary.length)
  for (let i = 0; i < binary.length; i++) bytes[i] = binary.charCodeAt(i)
  return bytes
}

/** Draw an image onto a canvas, one canvas pixel per dot. */
export function paintGrayImage(canvas: HTMLCanvasElement, { width, height, gray }: GrayImage) {
  canvas.width = width
  canvas.height = height
  const ctx = canvas.getContext('2d')
  if (!ctx) return
  const image = ctx.createImageData(width, height)
  for (let i = 0; i < gray.length; i++) {
    const v = gray[i] ?? 255
    image.data.set([v, v, v, 255], i * 4)
  }
  ctx.putImageData(image, 0, 0)
}
