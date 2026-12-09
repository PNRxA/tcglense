import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { flushPromises, mount } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'
import BulkThresholdField from '../BulkThresholdField.vue'
import { MAX_BULK_THRESHOLD_CENTS } from '@/lib/bulkThreshold'
import { useBulkThresholdStore } from '@/stores/bulkThreshold'

const INPUT = 'input[aria-label="Bulk threshold in US dollars"]'
// The field's quiet window before a draft reaches the store.
const QUIET_MS = 350

function mountField() {
  const pinia = createPinia()
  setActivePinia(pinia)
  return mount(BulkThresholdField, { attachTo: document.body, global: { plugins: [pinia] } })
}

describe('BulkThresholdField', () => {
  beforeEach(() => {
    localStorage.clear()
    document.body.innerHTML = ''
    // Only the timers: `flushPromises` rides `setImmediate`, which must stay real.
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] })
  })

  afterEach(() => {
    vi.useRealTimers()
  })

  it('shows the stored cents as US dollars and follows an external store change', async () => {
    const wrapper = mountField()
    const input = wrapper.get<HTMLInputElement>(INPUT)
    expect(input.element.value).toMatch(/USD\s*1\.00/)

    // Another control (the other cog, Settings) writes the shared store.
    useBulkThresholdStore().setCents(350)
    await flushPromises()
    expect(input.element.value).toMatch(/USD\s*3\.50/)
  })

  it('shows each step at once but writes the store once, after the quiet window', async () => {
    const wrapper = mountField()
    const store = useBulkThresholdStore()
    const setCents = vi.spyOn(store, 'setCents')
    const input = wrapper.get<HTMLInputElement>(INPUT)
    // The arrow keys step like the +/- buttons (whose press-and-hold needs pointer timing).
    for (let i = 0; i < 4; i++) {
      await input.trigger('keydown', { key: 'ArrowUp' })
      vi.advanceTimersByTime(QUIET_MS - 50)
    }
    await input.trigger('keydown', { key: 'ArrowDown' })
    await flushPromises()
    expect(input.element.value).toMatch(/USD\s*1\.75/)
    expect(setCents).not.toHaveBeenCalled()
    expect(store.cents).toBe(100)

    vi.advanceTimersByTime(QUIET_MS)
    expect(setCents).toHaveBeenCalledTimes(1)
    expect(store.cents).toBe(175)
  })

  it('flushes a pending edit when it unmounts', async () => {
    const wrapper = mountField()
    const store = useBulkThresholdStore()
    await wrapper.get(INPUT).trigger('keydown', { key: 'ArrowUp' })
    expect(store.cents).toBe(100)

    wrapper.unmount()
    expect(store.cents).toBe(125)
  })

  it('commits a typed dollar amount as whole cents', async () => {
    const wrapper = mountField()
    const store = useBulkThresholdStore()
    const input = wrapper.get(INPUT)
    await input.setValue('2.40')
    await input.trigger('blur')
    vi.advanceTimersByTime(QUIET_MS)
    expect(store.cents).toBe(240)
  })

  it('clamps a typed amount above the maximum to the maximum', async () => {
    const wrapper = mountField()
    const store = useBulkThresholdStore()
    const input = wrapper.get(INPUT)
    await input.setValue('25000')
    await input.trigger('blur')
    vi.advanceTimersByTime(QUIET_MS)
    expect(store.cents).toBe(MAX_BULK_THRESHOLD_CENTS)
  })
})
