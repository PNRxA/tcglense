import { describe, expect, it } from 'vitest'
import { ApiError } from '@/lib/api'
import { scanProblemFor } from '../scanProblem'

describe('scanProblemFor', () => {
  it.each([
    [new TypeError('Failed to fetch'), 'offline'],
    [new ApiError('Request timed out', 408), 'offline'],
    [new ApiError('slow down', 429), 'rate_limited'],
    [new ApiError('no index', 404, 'scanner_unavailable'), 'unavailable'],
    [new ApiError('not found', 404), 'unavailable'],
    [new ApiError('boom', 500), 'server'],
    [new ApiError('maintenance', 503), 'server'],
  ])('%s is %s', (error, code) => {
    expect(scanProblemFor(error)).toBe(code)
  })
})
