import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { effectScope, nextTick, ref } from 'vue'
import { useDebounced } from '@/composables/useDebounced'

beforeEach(() => {
  vi.useFakeTimers()
})

afterEach(() => {
  vi.useRealTimers()
})

describe('useDebounced', () => {
  it('starts at the current value and takes the latest once changes go quiet', async () => {
    const source = ref(1)
    const scope = effectScope()
    const debounced = scope.run(() => useDebounced(() => source.value, 300))!
    expect(debounced.value).toBe(1)

    source.value = 2
    await nextTick()
    vi.advanceTimersByTime(200)
    source.value = 3
    await nextTick()
    vi.advanceTimersByTime(200)
    // Each change restarts the wait.
    expect(debounced.value).toBe(1)
    vi.advanceTimersByTime(100)
    expect(debounced.value).toBe(3)
    scope.stop()
  })

  it('drops a pending change when its scope is disposed', async () => {
    const source = ref('a')
    const scope = effectScope()
    const debounced = scope.run(() => useDebounced(() => source.value, 300))!
    source.value = 'b'
    await nextTick()
    scope.stop()
    vi.advanceTimersByTime(300)
    expect(debounced.value).toBe('a')
  })
})
