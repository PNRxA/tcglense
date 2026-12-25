import { flushPromises } from '@vue/test-utils'
import { beforeEach, expect, it, vi } from 'vitest'
import { ref } from 'vue'

const getInfo = vi.hoisted(() => vi.fn<() => Promise<{ version: string; id: string }>>())
const config = ref<{ min_app_version: string | null } | undefined>()
vi.mock('@capacitor/app', () => ({ App: { getInfo } }))
vi.mock('@/composables/usePublicConfig', () => ({
  usePublicConfigQuery: () => ({ data: config, refetch: () => {}, isFetching: ref(false) }),
}))

import { storePageUrl } from '../storePage'
import { useUpdateRequired } from '../useUpdateRequired'

beforeEach(() => {
  config.value = undefined
  getInfo.mockReset().mockResolvedValue({ version: '0.37.0', id: 'com.example.app' })
})

it('blocks only on a definite answer', async () => {
  const { updateRequired } = useUpdateRequired()
  config.value = { min_app_version: '0.38.0' }
  expect(updateRequired.value).toBe(false)
  await flushPromises()
  expect(updateRequired.value).toBe(true)
  config.value = { min_app_version: '0.37' }
  expect(updateRequired.value).toBe(false)
  config.value = { min_app_version: null }
  expect(updateRequired.value).toBe(false)
  config.value = undefined
  expect(updateRequired.value).toBe(false)
})

it('stays open when the app’s own version cannot be read', async () => {
  getInfo.mockRejectedValue(new Error('no'))
  const { updateRequired } = useUpdateRequired()
  config.value = { min_app_version: '9.0.0' }
  await flushPromises()
  expect(updateRequired.value).toBe(false)
})

it('links the store page it can name', () => {
  expect(storePageUrl('android', 'com.example.app')).toContain('id=com.example.app')
  expect(storePageUrl('web', 'com.example.app')).toBeNull()
})
