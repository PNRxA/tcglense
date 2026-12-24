import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { mount } from '@vue/test-utils'
import { Printer } from '@lucide/vue'
import { describe, expect, it } from 'vitest'
import { ref } from 'vue'
import { createMemoryHistory, createRouter } from 'vue-router'
import DevicesPage from '../DevicesPage.vue'

async function mountPage(enabled: boolean) {
  const router = createRouter({
    history: createMemoryHistory(),
    routes: ['/printers', '/printers/pair', '/integrations'].map((path) => ({
      path,
      component: { template: '<div />' },
    })),
  })
  await router.push('/printers')
  const queryClient = new QueryClient({
    defaultOptions: { queries: { refetchOnMount: false } },
  })
  queryClient.setQueryData(['public-config'], { printers_enabled: enabled })
  return mount(DevicesPage, {
    props: {
      title: 'Printers',
      icon: Printer,
      pairTo: '/printers/pair',
      noun: 'printer',
      nounPlural: 'printers',
      enabled,
      query: { isPending: ref(false), isLoadingError: ref(false), isRefetchError: ref(false) },
      count: 0,
      max: 5,
    },
    global: { plugins: [router, [VueQueryPlugin, { queryClient }]] },
  })
}

describe('DevicesPage', () => {
  it.each([true, false])('links back to API & apps (kind enabled: %s)', async (enabled) => {
    const wrapper = await mountPage(enabled)
    const trail = wrapper.find('nav[aria-label="Breadcrumb"]')
    const back = trail.find('a')
    expect(back.attributes('href')).toBe('/integrations')
    expect(back.text()).toBe('API & apps')
    expect(trail.text()).toContain('Printers')
  })
})
