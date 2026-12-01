import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { enableAutoUnmount, mount } from '@vue/test-utils'
import SaleCountdown from '@/components/releases/SaleCountdown.vue'

// The countdown holds the shared module-level clock while mounted.
enableAutoUnmount(afterEach)

const SALE = { queue_opens_at: '2026-12-07T16:00:00Z', starts_at: '2026-12-07T17:00:00Z' }

describe('SaleCountdown', () => {
  beforeEach(() => {
    vi.useFakeTimers()
  })
  afterEach(() => {
    vi.useRealTimers()
  })

  it('reports `started` at once, and renders nothing, when mounted after the start', () => {
    // Mounted already past the start (the page sat open, or the group was judged a moment
    // early): the parent must still hear about it, without waiting for a phase change.
    vi.setSystemTime(new Date('2026-12-07T17:00:01Z'))
    const wrapper = mount(SaleCountdown, { props: { sale: SALE, dropCount: 2 } })
    expect(wrapper.emitted('started')).toHaveLength(1)
    expect(wrapper.find('[role="timer"]').exists()).toBe(false)
    expect(wrapper.text()).toBe('')

    // Ticking on emits nothing more.
    vi.advanceTimersByTime(3000)
    expect(wrapper.emitted('started')).toHaveLength(1)
  })

  it('emits nothing while the sale is still ahead', () => {
    vi.setSystemTime(new Date('2026-12-07T16:30:00Z'))
    const wrapper = mount(SaleCountdown, { props: { sale: SALE, dropCount: 1 } })
    expect(wrapper.emitted('started')).toBeUndefined()
    expect(wrapper.get('[role="timer"]').text()).toBe('30m 00s')
    expect(wrapper.text()).toContain('Secret Lair sale · 1 drop')
  })
})
