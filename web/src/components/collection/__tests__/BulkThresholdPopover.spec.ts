import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { flushPromises, mount } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'
import BulkThresholdPopover from '../BulkThresholdPopover.vue'
import { useBulkThresholdStore } from '@/stores/bulkThreshold'

// reka teleports the popover content to <body>, so reach it through the document.
function thresholdInput(): HTMLInputElement | null {
  return document.body.querySelector('input[aria-label="Bulk threshold in US dollars"]')
}

async function openPopover() {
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
  return { trigger, input: input! }
}

function stepUp(input: HTMLInputElement) {
  input.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowUp', bubbles: true }))
}

describe('BulkThresholdPopover', () => {
  beforeEach(() => {
    localStorage.clear()
    document.body.innerHTML = ''
    // Only the timers: `flushPromises` rides `setImmediate`, which must stay real.
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] })
  })

  afterEach(() => {
    vi.useRealTimers()
  })

  it('opens the shared threshold field from a labelled cog and edits the store in place', async () => {
    const { trigger, input } = await openPopover()
    expect(document.body.textContent).toContain('Cards worth less than this count as “bulk”')
    expect(document.body.textContent).toContain('US dollars')

    stepUp(input)
    await flushPromises()
    // The field's write is debounced; once it lands the popover is still open.
    vi.advanceTimersByTime(350)
    await flushPromises()
    expect(useBulkThresholdStore().cents).toBe(125)
    expect(thresholdInput()).not.toBeNull()
    expect(trigger.attributes('aria-expanded')).toBe('true')
  })

  it('commits a pending edit when the popover closes', async () => {
    const { trigger, input } = await openPopover()
    stepUp(input)
    await flushPromises()
    expect(useBulkThresholdStore().cents).toBe(100)

    await trigger.trigger('click')
    await flushPromises()
    expect(trigger.attributes('aria-expanded')).toBe('false')
    expect(thresholdInput()).toBeNull()
    expect(useBulkThresholdStore().cents).toBe(125)
  })
})
