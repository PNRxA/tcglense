import { describe, expect, it } from 'vitest'
import { tokenizeCost, tokenizeRules, wrapRich, type RichRun } from '../text'
import { fakeMeasurer } from './fakeMeasurer'

const FONT = { size: 20, weight: 500 }

function lineText(runs: { run: RichRun }[]) {
  return runs.map(({ run }) => (run.kind === 'text' ? run.text : `{${run.body}}`)).join('')
}

describe('tokenizeRules', () => {
  it('turns {…} into symbol runs', () => {
    expect(tokenizeRules('{T}: Add {G}.')).toEqual([
      { kind: 'symbol', body: 'T' },
      { kind: 'text', text: ': Add ' },
      { kind: 'symbol', body: 'G' },
      { kind: 'text', text: '.' },
    ])
  })

  it('sets parenthesised reminder text in italic, symbols included', () => {
    const runs = tokenizeRules('Flying (This can block {W}.)')
    expect(runs[0]).toEqual({ kind: 'text', text: 'Flying ' })
    expect(runs[1]).toEqual({ kind: 'text', text: '(This can block ', italic: true })
    expect(runs[2]).toEqual({ kind: 'symbol', body: 'W' })
    expect(runs[3]).toEqual({ kind: 'text', text: '.)', italic: true })
  })

  it('bolds a leading planeswalker loyalty cost', () => {
    expect(tokenizeRules('−3: Put target creature on top.')[0]).toEqual({
      kind: 'text',
      text: '−3: ',
      bold: true,
    })
    expect(tokenizeRules('+1: Draw a card.')[0]).toMatchObject({ text: '+1: ', bold: true })
    expect(tokenizeRules('Draw a card: then 2: nothing')[0]).toEqual({
      kind: 'text',
      text: 'Draw a card: then 2: nothing',
    })
  })
})

describe('tokenizeCost', () => {
  it('splits a mana cost into symbols', () => {
    expect(tokenizeCost('{2}{G/U}{G}').map((r) => (r.kind === 'symbol' ? r.body : r.text))).toEqual(
      ['2', 'G/U', 'G'],
    )
  })
})

describe('wrapRich', () => {
  it('breaks at spaces within the width', () => {
    // 10 dots per char at size 20 → 10 chars per 100-dot line.
    const lines = wrapRich([{ kind: 'text', text: 'aaaa bbbb cccc dd' }], 100, FONT, fakeMeasurer)
    expect(lines.map((l) => lineText(l.runs))).toEqual(['aaaa bbbb', 'cccc dd'])
    for (const line of lines) expect(line.width).toBeLessThanOrEqual(100)
  })

  it('keeps a symbol glued to the punctuation after it', () => {
    const runs = tokenizeRules('aaaaaaa {T}: bb')
    const lines = wrapRich(runs, 100, FONT, fakeMeasurer)
    expect(lines.map((l) => lineText(l.runs))).toEqual(['aaaaaaa', '{T}: bb'])
  })

  it('splits a single word wider than a line by characters', () => {
    const lines = wrapRich([{ kind: 'text', text: 'x'.repeat(25) }], 100, FONT, fakeMeasurer)
    expect(lines.map((l) => lineText(l.runs))).toEqual([
      'x'.repeat(10),
      'x'.repeat(10),
      'x'.repeat(5),
    ])
  })

  it('keeps style runs apart and positions them left to right', () => {
    const lines = wrapRich(tokenizeRules('ab (cd)'), 200, FONT, fakeMeasurer)
    expect(lines).toHaveLength(1)
    const runs = lines[0]!.runs
    expect(runs.map((r) => r.run)).toEqual([
      { kind: 'text', text: 'ab ' },
      { kind: 'text', text: '(cd)', italic: true },
    ])
    expect(runs[1]!.x).toBe(30)
  })

  it('returns no lines for empty input', () => {
    expect(wrapRich([], 100, FONT, fakeMeasurer)).toEqual([])
  })
})
