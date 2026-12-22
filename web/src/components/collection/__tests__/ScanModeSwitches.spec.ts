import { beforeEach, describe, expect, it } from 'vitest'
import { mount } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'
import ScanModeSwitches from '../ScanModeSwitches.vue'
import { useScanPreferencesStore } from '@/stores/scanPreferences'

describe('ScanModeSwitches', () => {
  beforeEach(() => {
    localStorage.clear()
    setActivePinia(createPinia())
  })

  it('turns hands-free on at any width, and auto-scroll steps aside for it', async () => {
    const wrapper = mount(ScanModeSwitches)
    const handsFree = wrapper.get('#scan-hands-free')
    expect(handsFree.attributes('aria-checked')).toBe('false')
    expect(wrapper.find('#scan-auto-scroll').exists()).toBe(true)

    await handsFree.trigger('click')
    expect(useScanPreferencesStore().handsFree).toBe(true)
    expect(handsFree.attributes('aria-checked')).toBe('true')
    expect(wrapper.find('#scan-auto-scroll').exists()).toBe(false)
  })

  it('gives its height to the live camera below lg', async () => {
    const wrapper = mount(ScanModeSwitches)
    const help = () => wrapper.get('#scan-hands-free-help').classes()
    expect(help()).not.toContain('max-lg:hidden')
    await wrapper.setProps({ compact: true })
    expect(help()).toContain('max-lg:hidden')
    expect(wrapper.html()).not.toContain('flex-col')
  })
})
