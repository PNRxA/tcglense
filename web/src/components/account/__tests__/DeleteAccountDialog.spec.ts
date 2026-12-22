import { onlineManager, QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { flushPromises, mount } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createMemoryHistory, createRouter } from 'vue-router'
import { ApiError, type User } from '@/lib/api'
import { useAuthStore } from '@/stores/auth'

const mocks = vi.hoisted(() => ({
  deleteAccount: vi.fn<(token: string, password: string) => Promise<void>>(),
  logout: vi.fn<() => Promise<void>>(),
  refresh: vi.fn<() => Promise<never>>(),
}))

vi.mock('@/lib/api', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/api')>()),
  deleteAccount: mocks.deleteAccount,
  logout: mocks.logout,
  refresh: mocks.refresh,
}))

import DeleteAccountDialog from '../DeleteAccountDialog.vue'

const USER: User = {
  id: 1,
  email: 'ash@pallet.town',
  created_at: '2026-01-01T00:00:00Z',
  username: null,
  discriminator: null,
  handle: null,
  currency: 'USD',
  accent: 'pink',
}

// The dialog renders through a portal in the real app; stub it down to its slot.
const DialogStub = {
  props: ['open'],
  emits: ['update:open'],
  template:
    '<div v-if="open"><button class="dismiss" @click="$emit(\'update:open\', false)" /><slot /></div>',
}
const PassThrough = { template: '<div><slot /></div>' }

async function mountDialog() {
  const pinia = createPinia()
  setActivePinia(pinia)
  const auth = useAuthStore()
  auth.accessToken = 'session-token'
  auth.user = USER
  const queryClient = new QueryClient()
  const router = createRouter({
    history: createMemoryHistory(),
    routes: ['/', '/settings'].map((path) => ({ path, component: PassThrough })),
  })
  await router.push('/settings')
  const wrapper = mount(DeleteAccountDialog, {
    props: { open: true, 'onUpdate:open': (open: boolean) => wrapper.setProps({ open }) },
    global: {
      plugins: [pinia, router, [VueQueryPlugin, { queryClient }]],
      stubs: {
        Dialog: DialogStub,
        DialogContent: PassThrough,
        DialogTitle: PassThrough,
        DialogDescription: PassThrough,
        DialogClose: PassThrough,
      },
    },
  })
  return { wrapper, auth, router }
}

type Wrapper = Awaited<ReturnType<typeof mountDialog>>['wrapper']
const PASSWORD = 'input[type="password"]'
const submitDisabled = (wrapper: Wrapper) =>
  wrapper.get('button[type="submit"]').attributes('disabled') !== undefined

beforeEach(() => {
  mocks.deleteAccount.mockReset()
  mocks.logout.mockReset().mockResolvedValue(undefined)
  mocks.refresh.mockReset().mockRejectedValue(new ApiError('no session', 401))
})

afterEach(() => onlineManager.setOnline(true))

describe('DeleteAccountDialog', () => {
  it('names the account and needs a password before it can be confirmed', async () => {
    const { wrapper } = await mountDialog()
    expect(wrapper.text()).toContain('ash@pallet.town')
    expect(submitDisabled(wrapper)).toBe(true)
    await wrapper.get('form').trigger('submit')
    expect(mocks.deleteAccount).not.toHaveBeenCalled()

    await wrapper.get(PASSWORD).setValue('hunter22')
    expect(submitDisabled(wrapper)).toBe(false)
  })

  it('signs out and goes home once the account is deleted', async () => {
    mocks.deleteAccount.mockResolvedValue(undefined)
    const { wrapper, auth, router } = await mountDialog()
    await wrapper.get(PASSWORD).setValue('hunter22')
    await wrapper.get('form').trigger('submit')
    await flushPromises()

    expect(mocks.deleteAccount).toHaveBeenCalledExactlyOnceWith('session-token', 'hunter22')
    expect(auth.isAuthenticated).toBe(false)
    expect(mocks.logout).toHaveBeenCalledOnce()
    expect(router.currentRoute.value.path).toBe('/')
    expect(wrapper.props('open')).toBe(false)
  })

  it('keeps the session on a wrong password, and asks for it again', async () => {
    mocks.deleteAccount.mockRejectedValue(new ApiError('incorrect password', 403))
    const { wrapper, auth, router } = await mountDialog()
    await wrapper.get(PASSWORD).setValue('wrong')
    await wrapper.get('form').trigger('submit')
    await flushPromises()

    expect(wrapper.get('[role="alert"]').text()).toBe('That password is incorrect.')
    expect((wrapper.get(PASSWORD).element as HTMLInputElement).value).toBe('')
    expect(submitDisabled(wrapper)).toBe(true)
    // One attempt, no token refresh: a 403 is not an expired session.
    expect(mocks.deleteAccount).toHaveBeenCalledOnce()
    expect(mocks.refresh).not.toHaveBeenCalled()
    expect(auth.isAuthenticated).toBe(true)
    expect(router.currentRoute.value.path).toBe('/settings')
  })

  it('cannot be dismissed or resubmitted while the deletion is on its way', async () => {
    let finish!: () => void
    mocks.deleteAccount.mockReturnValue(new Promise((resolve) => (finish = resolve)))
    const { wrapper } = await mountDialog()
    await wrapper.get(PASSWORD).setValue('hunter22')
    await wrapper.get('form').trigger('submit')
    await flushPromises()

    expect(submitDisabled(wrapper)).toBe(true)
    await wrapper.get('form').trigger('submit')
    await wrapper.get('.dismiss').trigger('click')
    expect(wrapper.props('open')).toBe(true)
    expect(mocks.deleteAccount).toHaveBeenCalledOnce()
    finish()
    await flushPromises()
    expect(wrapper.props('open')).toBe(false)
  })

  it('fails at once offline, and never deletes when the connection returns', async () => {
    mocks.deleteAccount.mockRejectedValue(new ApiError('Network error', 0))
    onlineManager.setOnline(false)
    const { wrapper, auth } = await mountDialog()
    await wrapper.get(PASSWORD).setValue('hunter22')
    await wrapper.get('form').trigger('submit')
    await flushPromises()

    expect(mocks.deleteAccount).toHaveBeenCalledOnce()
    expect(wrapper.find('[role="alert"]').exists()).toBe(true)
    onlineManager.setOnline(true)
    await flushPromises()
    expect(mocks.deleteAccount).toHaveBeenCalledOnce()
    expect(auth.isAuthenticated).toBe(true)
  })

  it('forgets a typed password when it is closed', async () => {
    const { wrapper } = await mountDialog()
    await wrapper.get(PASSWORD).setValue('hunter22')
    await wrapper.get('.dismiss').trigger('click')
    expect(wrapper.props('open')).toBe(false)
    await wrapper.setProps({ open: true })
    expect((wrapper.get(PASSWORD).element as HTMLInputElement).value).toBe('')
  })
})
