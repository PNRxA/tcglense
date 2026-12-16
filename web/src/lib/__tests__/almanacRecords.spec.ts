import { describe, expect, it } from 'vitest'
import {
  formatRecordValue,
  recordCopy,
  recordValueParts,
  unavailableRecordNote,
} from '@/lib/almanacRecords'

// The records page's wording.

describe('records', () => {
  it('words a known record and humanises an unknown one', () => {
    expect(recordCopy('most_rulings').title).toBe('Most rulings')
    expect(recordCopy('most_flavour_text')).toEqual({ title: 'Most flavour text', blurb: '' })
    expect(unavailableRecordNote('most_rulings')).toMatch(/rulings haven't been imported/)
  })

  it('splits a value into its figure and unit', () => {
    expect(recordValueParts('characters', 43, null)).toEqual({ figure: '43', unit: 'characters' })
    expect(recordValueParts('pips', 1, null)).toEqual({ figure: '1', unit: 'pip' })
    expect(recordValueParts('mana_value', 16, null)).toEqual({ figure: '16', unit: 'mana value' })
    expect(recordValueParts('year', 1993, '1993-08-05')).toEqual({
      figure: '1993-08-05',
      unit: 'first printed',
    })
    expect(formatRecordValue('weight_class', 2.5, null)).toBe('2.5 weight class')
  })
})
