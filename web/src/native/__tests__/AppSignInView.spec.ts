import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { flushPromises, mount } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'
import type { User } from '@/lib/api'
import type * as SignIn from '../signIn'

const mocks = vi.hoisted(() => ({
  query: {} as Record<string, string>,
  replace: vi.fn<(path: string) => Promise<void>>(),
  start: vi.fn<typeof SignIn.startSignIn>(),
  reopen: vi.fn<typeof SignIn.reopenSignIn>(),
  cancel: vi.fn<typeof SignIn.cancelSignIn>(),
}))
vi.mock('vue-router', () => ({
  useRoute: () => ({ query: mocks.query }),
  useRouter: () => ({ replace: mocks.replace }),
}))
vi.mock('@/lib/seo', () => ({ usePageMeta: () => undefined }))
vi.mock('../signIn', async () => {
  const { shallowRef } = await import('vue')
  return {
    signInPhase: shallowRef({ kind: 'idle' }),
    startSignIn: mocks.start,
    reopenSignIn: mocks.reopen,
    cancelSignIn: mocks.cancel,
  }
})

import { useAuthStore } from '@/stores/auth'
import AppSignInView from '../AppSignInView.vue'
import { signInPhase } from '../signIn'

const USER = { id: 1, email: 'ash@pallet.town' } as User
let wrapper: ReturnType<typeof mount>
const render = () => (wrapper = mount(AppSignInView))
const button = (text: string) => wrapper.findAll('button').find((b) => b.text() === text)

beforeEach(() => {
  setActivePinia(createPinia())
  vi.resetAllMocks()
  mocks.query = {}
  signInPhase.value = { kind: 'idle' }
})
afterEach(() => wrapper.unmount())

it('leaves for the page asked for when the stored session comes back', async () => {
  mocks.query = { redirect: '/collection' }
  render()
  expect(mocks.replace).not.toHaveBeenCalled()
  useAuthStore().setUser(USER)
  await flushPromises()
  expect(mocks.cancel).toHaveBeenCalled()
  expect(mocks.replace).toHaveBeenCalledExactlyOnceWith('/collection')
})

it('never leaves for another site', () => {
  mocks.query = { redirect: '//evil.example' }
  render()
  useAuthStore().setUser(USER)
  expect(mocks.replace).toHaveBeenCalledExactlyOnceWith('/')
})

it('leaves the end of a browser sign-in to the sign-in itself', () => {
  render()
  signInPhase.value = { kind: 'finishing' }
  useAuthStore().setUser(USER)
  signInPhase.value = { kind: 'idle' }
  expect(mocks.replace).not.toHaveBeenCalled()
})

it('reopens the pending page instead of starting over', async () => {
  signInPhase.value = { kind: 'waiting' }
  render()
  await button('Open the browser again')!.trigger('click')
  expect(mocks.reopen).toHaveBeenCalledTimes(1)
  expect(mocks.start).not.toHaveBeenCalled()
})

it('offers only Cancel until the browser opens', () => {
  signInPhase.value = { kind: 'starting' }
  render()
  expect(wrapper.findAll('button').map((b) => b.text())).toEqual(['Cancel'])
})
