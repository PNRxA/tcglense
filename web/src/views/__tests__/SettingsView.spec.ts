import { afterEach, describe, expect, it, vi } from 'vitest'
import { mount } from '@vue/test-utils'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { createPinia, setActivePinia } from 'pinia'
import SettingsView from '../SettingsView.vue'
import { useBulkThresholdStore } from '@/stores/bulkThreshold'

const THRESHOLD = 'input[aria-label="Bulk threshold in US dollars"]'

function mountSettings() {
  const pinia = createPinia()
  setActivePinia(pinia)
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  return mount(SettingsView, {
    global: {
      plugins: [pinia, [VueQueryPlugin, { queryClient }]],
      // Covered by DeleteAccountDialog.spec (it needs a router).
      stubs: { DeleteAccountCard: true },
    },
  })
}

describe('SettingsView', () => {
  afterEach(() => {
    vi.useRealTimers()
    localStorage.clear()
  })

  it('labels the canonical bulk threshold unambiguously as USD', () => {
    const wrapper = mountSettings()

    expect(wrapper.text()).toContain('Bulk threshold (USD)')
    expect(wrapper.text()).toContain('always measured in US dollars')
    expect(wrapper.get(THRESHOLD).attributes('aria-label')).toBe('Bulk threshold in US dollars')
  })

  it('keeps a bulk-threshold edit made just before leaving the page', async () => {
    // The field debounces its store write; leaving inside that window must not drop it.
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] })
    localStorage.clear()
    const wrapper = mountSettings()
    await wrapper.get(THRESHOLD).trigger('keydown', { key: 'ArrowUp' })
    expect(useBulkThresholdStore().cents).toBe(100)

    wrapper.unmount()
    expect(useBulkThresholdStore().cents).toBe(125)
  })
})
