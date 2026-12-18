import type { Measurer } from '../text'

/** A monospace-ish measurer: every character is half its font size wide (bold a touch wider),
 *  every symbol a disc of its size plus a 2-dot gap. Deterministic, DOM-free. */
export const fakeMeasurer: Measurer = {
  text: (text, font) => text.length * font.size * (font.weight >= 700 ? 0.55 : 0.5),
  symbol: (_body, size) => size + 2,
}
