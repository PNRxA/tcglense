import { describe, expect, it, vi } from 'vitest'
import { enhanceForOcr, isUsableRead, readEitherWay } from '../setLine'

const reads = (upright: string, flipped: string) =>
  vi.fn<(flipped: boolean) => Promise<string>>(async (f) => (f ? flipped : upright))

describe('readEitherWay', () => {
  it('stops at an upright read with a collector number', async () => {
    const read = reads('123/264 R NEO EN', 'R 0999 ABC')
    expect(await readEitherWay(read)).toEqual({ text: '123/264 R NEO EN', flipped: false })
    expect(read).toHaveBeenCalledTimes(1)
  })

  it('takes the other end when only that one reads', async () => {
    // A stray token parses as a set code; an upside-down title bar is full of them.
    expect(await readEitherWay(reads('TOLB 3E', 'R 0247 NEO EN'))).toEqual({
      text: 'R 0247 NEO EN',
      flipped: true,
    })
  })

  it('keeps the upright text when neither end reads', async () => {
    expect(await readEitherWay(reads('NEO EN', 'XQZ'))).toEqual({ text: 'NEO EN', flipped: false })
  })
})

describe('isUsableRead', () => {
  it('needs a collector number', () => {
    expect(isUsableRead('NEO EN')).toBe(false)
    expect(isUsableRead('R 0247 NEO')).toBe(true)
  })
})

describe('enhanceForOcr', () => {
  it('greys the strip and spreads light from dark, leaving alpha alone', () => {
    const strip = enhanceForOcr({
      data: new Uint8ClampedArray([200, 200, 200, 255, 50, 50, 50, 255, 255, 0, 0, 255]),
      width: 3,
      height: 1,
    })
    expect(Array.from(strip.data.slice(0, 4))).toEqual([248, 248, 248, 255])
    expect(Array.from(strip.data.slice(4, 8))).toEqual([12, 12, 12, 255])
    expect(strip.data[8]).toBe(strip.data[9])
  })
})
