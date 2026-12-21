import { describe, expect, it } from 'vitest'
import { isVersionBelow } from '../appVersion'

describe('isVersionBelow', () => {
  it.each([
    ['1.2.2', '1.2.3'],
    ['1.2.3', '1.3.0'],
    ['1.9.9', '2.0.0'],
    // Numeric, not alphabetical.
    ['1.9.0', '1.10.0'],
    // A missing part is zero.
    ['1.2', '1.2.1'],
    ['1', '1.0.1'],
  ])('%s is below %s', (current, minimum) => {
    expect(isVersionBelow(current, minimum)).toBe(true)
    expect(isVersionBelow(minimum, current)).toBe(false)
  })

  it('is not below an equal version, however it is spelled', () => {
    expect(isVersionBelow('1.2.3', '1.2.3')).toBe(false)
    expect(isVersionBelow('1.2', '1.2.0')).toBe(false)
    expect(isVersionBelow('1.2.0', '1.2')).toBe(false)
  })

  it('has nothing to be below when no minimum is set', () => {
    expect(isVersionBelow('0.0.1', null)).toBe(false)
    expect(isVersionBelow('0.0.1', undefined)).toBe(false)
    expect(isVersionBelow('0.0.1', '')).toBe(false)
  })

  it('never blocks on a version it cannot read', () => {
    expect(isVersionBelow('dev', '9.9.9')).toBe(false)
    expect(isVersionBelow('1.2.3-beta', '9.9.9')).toBe(false)
    expect(isVersionBelow('1.0.0', 'latest')).toBe(false)
    expect(isVersionBelow('1.0.0', '9.9.9.9')).toBe(false)
  })
})
