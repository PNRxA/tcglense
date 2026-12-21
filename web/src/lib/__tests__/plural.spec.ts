import { describe, expect, it } from 'vitest'
import { plural } from '@/lib/plural'

describe('plural', () => {
  it('picks the noun by count, grouping the number', () => {
    expect(plural(1, 'card')).toBe('1 card')
    expect(plural(0, 'card')).toBe('0 cards')
    expect(plural(3, 'gap')).toBe('3 gaps')
    expect(plural(2500, 'combo')).toBe('2,500 combos')
  })

  it('takes an irregular plural', () => {
    expect(plural(1, 'card or gap', 'cards and gaps')).toBe('1 card or gap')
    expect(plural(2, 'card or gap', 'cards and gaps')).toBe('2 cards and gaps')
  })
})
