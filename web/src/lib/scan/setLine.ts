// The printed set/collector line, read either way up. Holds the pure decisions around the
// OCR strip — how it is enhanced for tesseract, and which orientation of the card a read
// belongs to — so the camera composable only wires pixels to the worker.

import { parseSetHint } from './ocr'
import type { Pixels } from './stripWarp'

/** Card width the OCR strip is rendered at. The strip is ~60% of it, i.e. 600×123 px,
 * which puts the collector digits at the ~16-20 px height tesseract reads well; measured, 1220 and 1600 read no more. */
export const SET_LINE_CARD_WIDTH = 1000

/** Grayscale plus the contrast lift the strip has always had (`contrast(1.5)
 * brightness(1.05)`), done on the pixels: `CanvasRenderingContext2D.filter` is missing in
 * Safari, where the strip silently went to the OCR engine unenhanced. In place. */
export function enhanceForOcr(strip: Pixels): Pixels {
  const { data } = strip
  for (let i = 0; i < data.length; i += 4) {
    const luma = data[i]! * 0.2126 + data[i + 1]! * 0.7152 + data[i + 2]! * 0.0722
    const lifted = ((luma - 127.5) * 1.5 + 127.5) * 1.05
    data[i] = data[i + 1] = data[i + 2] = lifted
  }
  return strip
}

/** Whether a read is worth trusting over the other orientation. Only a collector number
 * counts: it is anchored (`123/264`, `R 0247`), whereas any stray 3-5 letter token parses
 * as a "set code" — and an upside-down title bar is full of those. */
export function isUsableRead(text: string): boolean {
  return parseSetHint(text).collectorNumber !== undefined
}

export interface OrientedRead {
  text: string
  /** True when the text came from the card's far end, i.e. the card is upside down. */
  flipped: boolean
}

/** Read the line upright, and only when that yields nothing usable try the card as though
 * it were upside down. The flipped read has to earn it: otherwise the upright text stands,
 * so a card whose line simply can't be read behaves exactly as before. */
export async function readEitherWay(
  read: (flipped: boolean) => Promise<string>,
): Promise<OrientedRead> {
  const upright = await read(false)
  if (isUsableRead(upright)) return { text: upright, flipped: false }
  const flipped = await read(true)
  return isUsableRead(flipped)
    ? { text: flipped, flipped: true }
    : { text: upright, flipped: false }
}
