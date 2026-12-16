import { describe, expect, it } from 'vitest'
import type { BinderImportPlan } from '@/lib/api'
import {
  defaultImportForm,
  gapsApply,
  importSpec,
  pageSpan,
  planSummary,
  type BinderImportForm,
} from '@/lib/binderImport'

// The import form → spec mapping sends only the options that apply (never one the server
// would refuse), and the plan wording keeps a product's total "guaranteed cards" (the sealed
// wording rule) and says why an import would be refused.

function form(over: Partial<BinderImportForm> = {}): BinderImportForm {
  return { ...defaultImportForm(), ...over }
}

function plan(over: Partial<BinderImportPlan> = {}): BinderImportPlan {
  return {
    source_name: 'Dummy Set',
    total: 281,
    placed: 140,
    reserved: 141,
    uncovered: 0,
    start_position: 0,
    slots_needed: 281,
    slots_available: 1080,
    fits: true,
    ...over,
  }
}

describe('importSpec', () => {
  it('is null until a source is chosen', () => {
    expect(importSpec(form(), { linked: true, empty: true })).toBeNull()
    expect(
      importSpec(form({ kind: 'product', setCode: 'dmb' }), { linked: true, empty: true }),
    ).toBeNull()
  })

  it('maps a linked set import, gaps included', () => {
    expect(importSpec(form({ setCode: 'dmb' }), { linked: true, empty: true })).toEqual({
      source: { kind: 'set', code: 'dmb' },
      order: 'number',
      fill: 'owned',
      leave_gaps: true,
    })
  })

  it('drops gaps when everything is placed, and fill on a standalone binder', () => {
    const all = form({ setCode: 'dmb', fill: 'all' })
    expect(gapsApply(all, { linked: true, empty: true })).toBe(false)
    expect(importSpec(all, { linked: true, empty: true })).not.toHaveProperty('leave_gaps')
    const standalone = importSpec(form({ kind: 'product', productId: '900004' }), {
      linked: false,
      empty: true,
    })
    expect(standalone).toEqual({ source: { kind: 'product', id: '900004' }, order: 'number' })
  })

  it('sends where to start only into a binder already in use', () => {
    const f = form({ setCode: 'dmb', start: 'next_slot', leaveGaps: false })
    expect(importSpec(f, { linked: true, empty: false })).toMatchObject({ start: 'next_slot' })
    expect(importSpec(f, { linked: true, empty: true })).not.toHaveProperty('start')
    expect(importSpec(f, { linked: true, empty: false })).not.toHaveProperty('leave_gaps')
  })
})

describe('planSummary', () => {
  it('words a set plan that fits, with the pages it spans', () => {
    const s = planSummary(plan(), { kind: 'set', rows: 3, cols: 3 })
    expect(s.parts.join(' · ')).toBe('281 cards · 140 placed · 141 gaps · fits (pages 1–32)')
    expect(s.tone).toBe('ok')
    expect(s.problem).toBeNull()
  })

  it("words a product's total as guaranteed cards", () => {
    const s = planSummary(
      plan({ total: 3, placed: 3, reserved: 0, slots_needed: 3, start_position: 9 }),
      { kind: 'product', rows: 3, cols: 3 },
    )
    expect(s.parts.join(' · ')).toBe('3 guaranteed cards · 3 placed · fits (page 2)')
  })

  it('warns about the collection, and refuses what does not fit or is empty', () => {
    expect(planSummary(plan({ uncovered: 12 }), { kind: 'set', rows: 3, cols: 3 })).toMatchObject({
      tone: 'warn',
    })
    expect(planSummary(plan({ uncovered: 12 }), { kind: 'set', rows: 3, cols: 3 }).parts).toContain(
      'adds 12 cards to your collection',
    )
    const over = planSummary(plan({ fits: false, slots_needed: 300, slots_available: 120 }), {
      kind: 'set',
      rows: 3,
      cols: 3,
    })
    expect(over.tone).toBe('error')
    expect(over.problem).toContain('300 slots')
    expect(over.problem).toContain('120')
    const none = planSummary(plan({ placed: 0, reserved: 0 }), { kind: 'set', rows: 3, cols: 3 })
    expect(none.tone).toBe('error')
    expect(none.problem).toContain('Nothing to import')
  })

  it('spans pages by the binder shape', () => {
    expect(pageSpan(0, 9, 3, 3)).toBe('page 1')
    expect(pageSpan(5, 9, 3, 3)).toBe('pages 1–2')
    expect(pageSpan(0, 0, 3, 3)).toBe('')
  })
})
