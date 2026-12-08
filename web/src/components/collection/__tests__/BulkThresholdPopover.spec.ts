import { beforeEach, describe, expect, it } from 'vitest'
import { flushPromises, mount } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'
import BulkThresholdPopover from '../BulkThresholdPopover.vue'
import { useBulkThresholdStore } from '@/stores/bulkThreshold'

// reka teleports the popover content to <body>, so reach it through the document.
function thresholdInput(): HTMLInputElement | null {
  return document.body.querySelector('input[aria-label="Bulk threshold in US dollars"]')
}

describe('BulkThresholdPopover', () => {
  beforeEach(() => {
    localStorage.clear()
    document.body.innerHTML = ''
  })

  it('opens the shared threshold field from a labelled cog and edits the store live', async () => {
    const pinia = createPinia()
    setActivePinia(pinia)
    const wrapper = mount(BulkThresholdPopover, {
      attachTo: document.body,
      global: { plugins: [pinia] },
    })
    const trigger = wrapper.get('button[aria-label="Change bulk threshold"]')
    expect(thresholdInput()).toBeNull()

    await trigger.trigger('click')
    await flushPromises()
    const input = thresholdInput()
    expect(input).not.toBeNull()
    expect(document.body.textContent).toContain('Cards worth less than this count as “bulk”')
    expect(document.body.textContent).toContain('US dollars')

    input!.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowUp', bubbles: true }))
    await flushPromises()
    expect(useBulkThresholdStore().cents).toBe(125)
    // The edit applies in place: the popover stays open.
    expect(thresholdInput()).not.toBeNull()
    expect(trigger.attributes('aria-expanded')).toBe('true')
  })
})
