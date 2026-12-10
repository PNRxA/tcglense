import { describe, expect, it } from 'vitest'
import type { RuleEntry, RuleKind } from '@/lib/api'
import { childDepth } from '@/composables/useRules'

function entry(number: string, kind: RuleKind): RuleEntry {
  return { number, kind, text: '', heading: false, examples: [], child_count: 0 }
}

describe('childDepth', () => {
  it('sits a section’s rules and a rule’s subrules at the left edge', () => {
    expect(childDepth(entry('702', 'rule'), entry('7', 'section'))).toBe(0)
    expect(childDepth(entry('613.1', 'subrule'), entry('613', 'rule'))).toBe(0)
    expect(childDepth(entry('702.19a', 'sub_subrule'), entry('702.19', 'subrule'))).toBe(0)
  })

  it('indents a lettered subrule under its subrule on a rule’s page', () => {
    expect(childDepth(entry('613.1a', 'sub_subrule'), entry('613', 'rule'))).toBe(1)
  })
})
