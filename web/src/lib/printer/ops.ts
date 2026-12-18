import type { Bitmap } from './raster'
import type { FontSpec } from './text'

// The draw list a layout produces and the canvas adapter executes. Coordinates are printer
// dots (x right from the left edge of the 384-dot line, y down from the top of the print).

export type DrawOp =
  /** Text at baseline `y`; `align` anchors `x` (left edge, centre or right edge). */
  | { kind: 'text'; x: number; y: number; text: string; font: FontSpec; align?: TextAlign }
  /** A `{body}` symbol whose box starts at `x`, centred vertically on `cy`. */
  | { kind: 'symbol'; x: number; cy: number; size: number; body: string }
  /** Art slot `slot` (an index into the plan's art list), dithered into the box. */
  | { kind: 'art'; slot: number; x: number; y: number; w: number; h: number }
  /** A rectangle: solid when `fill`, else an outline `line` dots thick. */
  | { kind: 'rect'; x: number; y: number; w: number; h: number; fill: boolean; line?: number }
  /** A horizontal rule `thickness` dots tall; `dash` = [on, off] lengths for a dashed rule. */
  | { kind: 'hline'; x1: number; x2: number; y: number; thickness: number; dash?: [number, number] }
  /** A ready-made 1-bit bitmap (test patterns), placed as-is — no threshold, no dither. */
  | { kind: 'bitmap'; x: number; y: number; bitmap: Bitmap }

export type TextAlign = 'left' | 'center' | 'right'

/** A finished layout: everything to draw, and how many rows tall the print is. */
export interface Layout {
  ops: DrawOp[]
  height: number
}
