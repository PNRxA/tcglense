import { afterEach, describe, expect, it, vi } from 'vitest'
import { defineComponent } from 'vue'
import { flushPromises, mount } from '@vue/test-utils'
import { onlineManager, QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { useScanMutation } from '@/composables/useScan'

vi.mock('@/stores/auth', () => ({
  useAuthStore: () => ({ authFetch: () => Promise.reject(new TypeError('Failed to fetch')) }),
}))

describe('useScanMutation', () => {
  afterEach(() => onlineManager.setOnline(true))

  it('fails at once offline instead of holding the scan until the connection is back', async () => {
    let scan!: ReturnType<typeof useScanMutation>
    const wrapper = mount(
      defineComponent({
        setup() {
          scan = useScanMutation()
          return () => null
        },
      }),
      { global: { plugins: [[VueQueryPlugin, { queryClient: new QueryClient() }]] } },
    )
    onlineManager.setOnline(false)
    const failed = vi.fn<(error: unknown) => void>()
    void scan.mutateAsync({ game: 'mtg', fingerprints: [] }).catch(failed)
    await flushPromises()
    expect(failed).toHaveBeenCalledWith(expect.any(TypeError))
    wrapper.unmount()
  })
})
