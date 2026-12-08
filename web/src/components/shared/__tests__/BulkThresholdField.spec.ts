import { beforeEach, describe, expect, it } from 'vitest'
import { flushPromises, mount } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'
import BulkThresholdField from '../BulkThresholdField.vue'
import { useBulkThresholdStore } from '@/stores/bulkThreshold'

const INPUT = 'input[aria-label="Bulk threshold in US dollars"]'

function mountField() {
  const pinia = createPinia()
  setActivePinia(pinia)
  return mount(BulkThresholdField, { attachTo: document.body, global: { plugins: [pinia] } })
}

describe('BulkThresholdField', () => {
  beforeEach(() => {
    localStorage.clear()
    document.body.innerHTML = ''
  })

  it('shows the stored cents as US dollars and follows the store', async () => {
    const wrapper = mountField()
    const input = wrapper.get<HTMLInputElement>(INPUT)
    expect(input.element.value).toMatch(/USD\s*1\.00/)

    useBulkThresholdStore().setCents(350)
    await flushPromises()
    expect(input.element.value).toMatch(/USD\s*3\.50/)
  })

  it('writes the stepped dollars back to the store as whole cents', async () => {
    const wrapper = mountField()
    const store = useBulkThresholdStore()
    const input = wrapper.get(INPUT)
    // The arrow keys step like the +/- buttons (whose press-and-hold needs pointer timing).
    await input.trigger('keydown', { key: 'ArrowUp' })
    expect(store.cents).toBe(125)
    await input.trigger('keydown', { key: 'ArrowDown' })
    await input.trigger('keydown', { key: 'ArrowDown' })
    expect(store.cents).toBe(75)
  })

  it('commits a typed dollar amount as clamped, rounded cents', async () => {
    const wrapper = mountField()
    const store = useBulkThresholdStore()
    const input = wrapper.get(INPUT)
    await input.setValue('2.40')
    await input.trigger('blur')
    expect(store.cents).toBe(240)
  })
})
