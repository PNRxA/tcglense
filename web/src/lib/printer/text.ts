// Rich-text tokenising and word wrapping for the print layout — pure, with text measurement
// injected (`Measurer`), so it is unit-tested without a canvas. The canvas adapter supplies a
// `CanvasRenderingContext2D.measureText`-backed measurer at render time.

/** A font as the layout reasons about it; the adapter maps it onto a CSS font string. */
export interface FontSpec {
  size: number
  weight: number
  italic?: boolean
}

/** Width oracle for text runs and mana symbols. */
export interface Measurer {
  text(text: string, font: FontSpec): number
  /** Advance width of a `{body}` symbol drawn at `size` (glyph disc, or its text fallback). */
  symbol(body: string, size: number): number
}

/** A run of text in one style, or one `{…}` symbol (its body: `G`, `T`, `2/W`). */
export type RichRun =
  | { kind: 'text'; text: string; bold?: boolean; italic?: boolean }
  | { kind: 'symbol'; body: string }

/** A run placed on a wrapped line at horizontal offset `x`. */
export interface PlacedRun {
  x: number
  width: number
  run: RichRun
}

export interface WrappedLine {
  runs: PlacedRun[]
  width: number
}

/** The concrete font a run is drawn in, given its block's base font. */
export function runFont(run: RichRun, base: FontSpec): FontSpec {
  if (run.kind === 'symbol') return base
  return {
    size: base.size,
    weight: run.bold ? Math.max(base.weight, 700) : base.weight,
    italic: run.italic ?? base.italic,
  }
}

/** Size a symbol is drawn at inside text of `fontSize` (slightly under the em, like print). */
export function symbolSize(fontSize: number): number {
  return Math.round(fontSize * 0.92)
}

function runWidth(run: RichRun, base: FontSpec, measure: Measurer): number {
  return run.kind === 'symbol'
    ? measure.symbol(run.body, symbolSize(base.size))
    : measure.text(run.text, runFont(run, base))
}

const SYMBOL_RE = /\{([^{}]+)\}/g
// A planeswalker loyalty ability's cost at the start of a paragraph: `+1:`, `−2:`, `0:`, `−X:`.
const LOYALTY_COST_RE = /^([+−-]?(?:\d+|X)):\s*/

/**
 * Split one paragraph of rules text into runs: `{…}` symbols become symbol runs, parenthesised
 * reminder text is italic, and a leading planeswalker loyalty cost is bold.
 */
export function tokenizeRules(paragraph: string): RichRun[] {
  const runs: RichRun[] = []
  let text = paragraph
  const cost = LOYALTY_COST_RE.exec(text)
  if (cost) {
    runs.push({ kind: 'text', text: `${cost[1]}: `, bold: true })
    text = text.slice(cost[0].length)
  }
  let depth = 0
  // Walk symbols first, then split each text stretch on parentheses, tracking nesting depth
  // across stretches (reminder text often contains symbols: "({T}: Add {G}.)").
  let last = 0
  const pushText = (chunk: string) => {
    let start = 0
    for (let i = 0; i < chunk.length; i++) {
      const ch = chunk[i]
      if (ch === '(') {
        if (i > start) runs.push(textRun(chunk.slice(start, i), depth > 0))
        depth++
        start = i
      } else if (ch === ')') {
        runs.push(textRun(chunk.slice(start, i + 1), depth > 0))
        depth = Math.max(0, depth - 1)
        start = i + 1
      }
    }
    if (start < chunk.length) runs.push(textRun(chunk.slice(start), depth > 0))
  }
  for (const match of text.matchAll(SYMBOL_RE)) {
    const start = match.index ?? 0
    if (start > last) pushText(text.slice(last, start))
    runs.push({ kind: 'symbol', body: match[1] ?? '' })
    last = start + match[0].length
  }
  if (last < text.length) pushText(text.slice(last))
  return runs.filter((run) => run.kind === 'symbol' || run.text.length > 0)
}

function textRun(text: string, italic: boolean): RichRun {
  return italic ? { kind: 'text', text, italic: true } : { kind: 'text', text }
}

/** A mana cost (`{2}{G}{G}`) as symbol runs; anything outside braces stays text. */
export function tokenizeCost(cost: string): RichRun[] {
  const runs: RichRun[] = []
  let last = 0
  for (const match of cost.matchAll(SYMBOL_RE)) {
    const start = match.index ?? 0
    if (start > last) runs.push({ kind: 'text', text: cost.slice(last, start) })
    runs.push({ kind: 'symbol', body: match[1] ?? '' })
    last = start + match[0].length
  }
  if (last < cost.length) runs.push({ kind: 'text', text: cost.slice(last) })
  return runs.filter((run) => run.kind === 'symbol' || run.text.trim().length > 0)
}

/** Total advance width of runs laid end to end. */
export function measureRuns(runs: RichRun[], base: FontSpec, measure: Measurer): number {
  return runs.reduce((sum, run) => sum + runWidth(run, base, measure), 0)
}

interface Word {
  pieces: RichRun[]
  /** Width of the whitespace before this word (in the style of that whitespace). */
  spaceBefore: number
  spaceRun: RichRun | null
}

/** Break runs into unbreakable words (pieces between whitespace, symbols glued to text). */
function toWords(runs: RichRun[], base: FontSpec, measure: Measurer): Word[] {
  const words: Word[] = []
  let current: RichRun[] = []
  let pendingSpace: RichRun | null = null
  const flush = () => {
    if (current.length === 0) return
    words.push({
      pieces: current,
      spaceBefore: pendingSpace && words.length ? runWidth(pendingSpace, base, measure) : 0,
      spaceRun: words.length ? pendingSpace : null,
    })
    current = []
    pendingSpace = null
  }
  for (const run of runs) {
    if (run.kind === 'symbol') {
      current.push(run)
      continue
    }
    const parts = run.text.split(/(\s+)/)
    for (const part of parts) {
      if (!part) continue
      if (/^\s+$/.test(part)) {
        flush()
        pendingSpace = { ...run, text: ' ' }
      } else {
        current.push({ ...run, text: part })
      }
    }
  }
  flush()
  return words
}

/** Split a word wider than a whole line into line-sized chunks, character by character. */
function splitLongWord(word: Word, maxWidth: number, base: FontSpec, measure: Measurer): Word[] {
  const out: Word[] = []
  let chunk: RichRun[] = []
  let chunkWidth = 0
  const push = () => {
    if (chunk.length) out.push({ pieces: chunk, spaceBefore: 0, spaceRun: null })
    chunk = []
    chunkWidth = 0
  }
  for (const piece of word.pieces) {
    if (piece.kind === 'symbol') {
      const w = runWidth(piece, base, measure)
      if (chunkWidth + w > maxWidth && chunk.length) push()
      chunk.push(piece)
      chunkWidth += w
      continue
    }
    for (const ch of Array.from(piece.text)) {
      const run: RichRun = { ...piece, text: ch }
      const w = runWidth(run, base, measure)
      if (chunkWidth + w > maxWidth && chunk.length) push()
      const prev = chunk[chunk.length - 1]
      if (prev && prev.kind === 'text' && sameStyle(prev, run)) prev.text += ch
      else chunk.push(run)
      chunkWidth += w
    }
  }
  push()
  if (out[0]) {
    out[0].spaceBefore = word.spaceBefore
    out[0].spaceRun = word.spaceRun
  }
  return out
}

function sameStyle(a: RichRun, b: RichRun): boolean {
  return (
    a.kind === 'text' &&
    b.kind === 'text' &&
    Boolean(a.bold) === Boolean(b.bold) &&
    Boolean(a.italic) === Boolean(b.italic)
  )
}

/**
 * Greedy word wrap of rich runs into lines no wider than `maxWidth`. Breaks only at
 * whitespace; a single word wider than a line is split by characters. Adjacent same-style text
 * on a line is merged back into one run (one draw call, natural kerning).
 */
export function wrapRich(
  runs: RichRun[],
  maxWidth: number,
  base: FontSpec,
  measure: Measurer,
): WrappedLine[] {
  const words = toWords(runs, base, measure).flatMap((word) =>
    measureRuns(word.pieces, base, measure) > maxWidth
      ? splitLongWord(word, maxWidth, base, measure)
      : [word],
  )
  const lines: WrappedLine[] = []
  let line: PlacedRun[] = []
  let x = 0
  const pushLine = () => {
    if (line.length) lines.push({ runs: mergeRuns(line, base, measure), width: x })
    line = []
    x = 0
  }
  for (const word of words) {
    const width = measureRuns(word.pieces, base, measure)
    if (line.length && x + word.spaceBefore + width > maxWidth) pushLine()
    if (line.length && word.spaceRun) {
      line.push({ x, width: word.spaceBefore, run: word.spaceRun })
      x += word.spaceBefore
    }
    for (const piece of word.pieces) {
      const w = runWidth(piece, base, measure)
      line.push({ x, width: w, run: piece })
      x += w
    }
  }
  pushLine()
  return lines
}

function mergeRuns(runs: PlacedRun[], base: FontSpec, measure: Measurer): PlacedRun[] {
  const out: PlacedRun[] = []
  for (const placed of runs) {
    const prev = out[out.length - 1]
    if (prev && prev.run.kind === 'text' && placed.run.kind === 'text') {
      if (sameStyle(prev.run, placed.run)) {
        const run = { ...prev.run, text: prev.run.text + placed.run.text }
        out[out.length - 1] = { x: prev.x, width: runWidth(run, base, measure), run }
        continue
      }
    }
    out.push({ ...placed })
  }
  // A style change can leave a lone space run; drop trailing whitespace-only runs.
  while (out.length) {
    const tail = out[out.length - 1]
    if (tail && tail.run.kind === 'text' && tail.run.text.trim() === '') out.pop()
    else break
  }
  return out
}
