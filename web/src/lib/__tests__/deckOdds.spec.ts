import { describe, expect, it } from 'vitest'
import {
  MAX_CONDITION_COUNT,
  MAX_ODDS_CONDITIONS,
  ROLE_OPTIONS,
  encodeConditions,
  escapeOddsName,
  incompleteReason,
  isComplete,
  newCondition,
  percentLabel,
  type OddsConditionDraft,
} from '@/lib/deckOdds'

function draft(patch: Partial<OddsConditionDraft>): OddsConditionDraft {
  return { ...newCondition(), ...patch }
}

describe('encodeConditions', () => {
  it('spells every group in the server grammar, count first', () => {
    expect(
      encodeConditions([
        draft({ kind: 'lands', min: 2 }),
        draft({ kind: 'role', role: 'ramp', min: 1 }),
        draft({ kind: 'cards', names: ['Sol Ring', 'Arcane Signet'], min: 1, max: 2 }),
        draft({ kind: 'section', section: ' Main deck ', min: 0, max: 1 }),
      ]),
    ).toBe('2:lands;1:role:ramp;1-2:cards:Sol Ring|Arcane Signet;0-1:section:Main deck')
  })

  it('escapes the separators inside a name and keeps colons as they are', () => {
    expect(escapeOddsName('A;B|C\\D')).toBe('A\\;B\\|C\\\\D')
    expect(
      encodeConditions([
        draft({ kind: 'cards', names: ['Circle of Protection: Red', 'Who|What|When'] }),
      ]),
    ).toBe('1:cards:Circle of Protection: Red|Who\\|What\\|When')
  })

  it('sends only complete conditions, at most four', () => {
    expect(encodeConditions([draft({ kind: 'cards', names: [] })])).toBe('')
    expect(encodeConditions([draft({ kind: 'section', section: '' }), draft({ min: 3 })])).toBe(
      '3:lands',
    )
    const many = Array.from({ length: MAX_ODDS_CONDITIONS + 2 }, () => draft({}))
    expect(encodeConditions(many).split(';')).toHaveLength(MAX_ODDS_CONDITIONS)
  })
})

describe('isComplete', () => {
  it('mirrors the server bounds', () => {
    expect(isComplete(draft({}))).toBe(true)
    expect(isComplete(draft({ min: 0 }))).toBe(false)
    expect(isComplete(draft({ min: 0, max: 0 }))).toBe(true)
    expect(isComplete(draft({ min: 3, max: 2 }))).toBe(false)
    expect(isComplete(draft({ min: MAX_CONDITION_COUNT + 1 }))).toBe(false)
    expect(isComplete(draft({ min: 1, max: MAX_CONDITION_COUNT + 1 }))).toBe(false)
    expect(isComplete(draft({ min: 1.5 }))).toBe(false)
    // A role group is a floor, so it takes no upper bound.
    expect(isComplete(draft({ kind: 'role', max: 2 }))).toBe(false)
    expect(isComplete(draft({ kind: 'role' }))).toBe(true)
    expect(isComplete(draft({ kind: 'section', section: '  ' }))).toBe(false)
  })
})

describe('incompleteReason', () => {
  it('is null for a complete draft', () => {
    expect(incompleteReason(draft({}))).toBeNull()
    expect(incompleteReason(draft({ kind: 'cards', names: ['Sol Ring'], min: 1, max: 2 }))).toBe(
      null,
    )
  })

  it('names a count problem before what the kind still needs', () => {
    // "At least" raised past "At most" on a row whose card is already picked.
    expect(incompleteReason(draft({ kind: 'cards', names: ['Sol Ring'], min: 3, max: 2 }))).toBe(
      'Give an "at most" from 3 to 8.',
    )
    expect(incompleteReason(draft({ kind: 'section', section: '', min: 3, max: 2 }))).toBe(
      'Give an "at most" from 3 to 8.',
    )
    expect(incompleteReason(draft({ min: MAX_CONDITION_COUNT + 1 }))).toBe(
      'Give an "at least" from 0 to 8.',
    )
    expect(incompleteReason(draft({ min: 0 }))).toBe('Give at least 1, or an upper bound.')
    expect(incompleteReason(draft({ kind: 'role', min: 0 }))).toBe('Give at least 1.')
    expect(incompleteReason(draft({ kind: 'role', max: 2 }))).toBe('A role takes no upper bound.')
  })

  it('then names what the kind still needs', () => {
    expect(incompleteReason(draft({ kind: 'cards', names: [] }))).toBe('Add a card to count.')
    expect(incompleteReason(draft({ kind: 'section', section: ' ' }))).toBe('Choose a section.')
  })
})

describe('vocabulary', () => {
  it('offers every role once, ramp first', () => {
    expect(ROLE_OPTIONS[0]).toEqual({ value: 'ramp', label: 'Ramp' })
    expect(new Set(ROLE_OPTIONS.map((role) => role.value)).size).toBe(8)
  })

  it('gives every new condition its own key', () => {
    expect(newCondition().id).not.toBe(newCondition().id)
  })

  it('prints a probability the way the stats panel does', () => {
    expect(percentLabel(0.5)).toBe('50%')
    expect(percentLabel(0.4123)).toBe('41.2%')
    expect(percentLabel(1)).toBe('100%')
  })
})
