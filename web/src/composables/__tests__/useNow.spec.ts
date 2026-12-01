import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { effectScope } from 'vue'
import { NOW_TICK_MS, useNow } from '@/composables/useNow'

describe('useNow', () => {
  beforeEach(() => {
    vi.useFakeTimers()
    vi.setSystemTime(new Date('2026-12-01T00:00:00Z'))
  })
  afterEach(() => {
    vi.useRealTimers()
  })

  it('shares one ticking clock and stops it when the last subscriber leaves', () => {
    const a = effectScope()
    const b = effectScope()
    const nowA = a.run(() => useNow())!
    const nowB = b.run(() => useNow())!
    expect(vi.getTimerCount()).toBe(1)
    expect(nowA.value).toBe(Date.parse('2026-12-01T00:00:00Z'))

    vi.advanceTimersByTime(NOW_TICK_MS)
    expect(nowA.value).toBe(Date.parse('2026-12-01T00:00:01Z'))
    expect(nowB.value).toBe(nowA.value)

    a.stop()
    expect(vi.getTimerCount()).toBe(1)
    b.stop()
    expect(vi.getTimerCount()).toBe(0)

    // A fresh subscriber starts it again, reading the clock straight away.
    vi.setSystemTime(new Date('2026-12-02T00:00:00Z'))
    const c = effectScope()
    const nowC = c.run(() => useNow())!
    expect(nowC.value).toBe(Date.parse('2026-12-02T00:00:00Z'))
    expect(vi.getTimerCount()).toBe(1)
    c.stop()
    expect(vi.getTimerCount()).toBe(0)
  })
})
