import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { enableAutoUnmount, mount, RouterLinkStub } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'
import type { OAuthGrantInfo } from '@/lib/api/generated'
import { ASSISTANT_ADD_EXAMPLE } from '@/lib/assistantAdd'
import { CONNECTED_APPS_PATH } from '@/lib/oauthConsent'
import { useScanPreferencesStore } from '@/stores/scanPreferences'
import ScanAssistantTip from '../ScanAssistantTip.vue'

const grants = vi.hoisted(() => ({
  isPending: { value: false },
  data: { value: undefined as unknown },
}))
vi.mock('@/composables/useOAuthGrants', () => ({ useOAuthGrantsQuery: () => grants }))

const grant = (over: Partial<OAuthGrantInfo>): OAuthGrantInfo => ({
  id: 1,
  client_name: 'An app',
  redirect_host: 'example.com',
  scope: 'read write',
  resource_kind: 'mcp',
  created_at: '',
  last_used_at: null,
  ...over,
})
const mountTip = () =>
  mount(ScanAssistantTip, { global: { stubs: { RouterLink: RouterLinkStub } } })

enableAutoUnmount(afterEach)
beforeEach(() => {
  localStorage.clear()
  setActivePinia(createPinia())
  grants.isPending.value = false
  grants.data.value = undefined
})

describe('ScanAssistantTip', () => {
  it('waits for the grants rather than swapping its wording on screen', () => {
    grants.isPending.value = true
    expect(mountTip().find('section').exists()).toBe(false)
  })

  it('offers to connect unless an assistant that can add cards already is', () => {
    const none = [undefined, [], [grant({ resource_kind: 'api' })], [grant({ scope: 'read' })]]
    for (const data of none) {
      grants.data.value = data && { data }
      const tip = mountTip()
      expect(tip.text()).toContain('Connect an assistant')
      expect(tip.text()).toContain(ASSISTANT_ADD_EXAMPLE)
      expect(tip.findComponent(RouterLinkStub).props('to')).toBe(CONNECTED_APPS_PATH)
    }
    grants.data.value = { data: [grant({})] }
    const tip = mountTip()
    expect(tip.text()).toContain('Your AI assistant is connected.')
    expect(tip.text()).toContain(ASSISTANT_ADD_EXAMPLE)
    expect(tip.text()).not.toContain('Connect an assistant')
  })

  it('is hidden for good on this device', async () => {
    await mountTip().find('button[aria-label="Hide this tip"]').trigger('click')
    expect(useScanPreferencesStore().assistantTipDismissed).toBe(true)
    setActivePinia(createPinia())
    expect(useScanPreferencesStore().assistantTipDismissed).toBe(true)
  })
})
