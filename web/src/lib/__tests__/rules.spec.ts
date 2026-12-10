import { describe, expect, it } from 'vitest'
import type { RuleRef, RulesSource } from '@/lib/api'
import {
  clipText,
  formatEffectiveDate,
  ruleCrumbs,
  ruleLabel,
  ruleMetaDescription,
  rulePath,
  rulesPath,
} from '@/lib/rules'

const source: RulesSource = {
  name: 'Magic: The Gathering Comprehensive Rules',
  publisher: 'Wizards of the Coast',
  url: 'https://magic.wizards.com/en/rules',
}

const section: RuleRef = { number: '7', kind: 'section', text: 'Additional Rules', heading: true }
const rule: RuleRef = { number: '702', kind: 'rule', text: 'Keyword Abilities', heading: true }
const trample: RuleRef = { number: '702.19', kind: 'subrule', text: 'Trample', heading: true }

describe('rules paths', () => {
  it('builds game-scoped paths', () => {
    expect(rulesPath('mtg')).toBe('/rules/mtg')
    expect(rulePath('mtg', '702.19b')).toBe('/rules/mtg/702.19b')
  })
})

describe('ruleLabel', () => {
  it('names a heading by its title and a rule by the start of its sentence', () => {
    expect(ruleLabel(trample)).toBe('702.19 Trample')
    const long = {
      number: '702.19b',
      text: 'The controller of an attacking creature with trample first assigns damage',
      heading: false,
    }
    expect(ruleLabel(long, 32)).toBe('702.19b The controller of an attacking…')
  })
})

describe('clipText', () => {
  it('keeps short text and clips long text at a word boundary', () => {
    expect(clipText('Short.', 20)).toBe('Short.')
    expect(clipText('one two three four', 12)).toBe('one two…')
  })
})

describe('ruleCrumbs', () => {
  it('runs Home › Rules › ancestors › entry, each ancestor linked', () => {
    expect(ruleCrumbs('mtg', [section, rule], trample)).toEqual([
      { label: 'Home', to: '/' },
      { label: 'Rules', to: '/rules/mtg' },
      { label: '7 Additional Rules', to: '/rules/mtg/7' },
      { label: '702 Keyword Abilities', to: '/rules/mtg/702' },
      { label: '702.19 Trample' },
    ])
  })
})

describe('ruleMetaDescription', () => {
  it('leads a heading with the document and its first child', () => {
    const first = { number: '702.19a', text: 'Trample is a static ability.', heading: false }
    expect(ruleMetaDescription(trample, source, first)).toBe(
      'Magic: The Gathering Comprehensive Rules 702.19, Trample. 702.19a Trample is a static ability.',
    )
  })

  it('leads a rule with its own text, clipped and mana braces stripped', () => {
    const entry = { number: '605.1a', text: `Pay {T}: ${'word '.repeat(60)}`, heading: false }
    const description = ruleMetaDescription(entry, source)
    expect(description.startsWith('605.1a Pay T:')).toBe(true)
    expect(description.length).toBeLessThanOrEqual(160)
    expect(description.endsWith('…')).toBe(true)
  })
})

describe('formatEffectiveDate', () => {
  it('renders the ISO date as a local calendar day', () => {
    expect(formatEffectiveDate('2026-11-06')).toBe('November 6, 2026')
  })

  it('falls back to the raw text when it does not parse', () => {
    expect(formatEffectiveDate('soon')).toBe('soon')
  })
})
