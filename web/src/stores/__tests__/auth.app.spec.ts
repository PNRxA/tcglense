import { beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import type * as Session from '@/native/session'

const session = vi.hoisted(() => ({
  refreshStoredSession: vi.fn<typeof Session.refreshStoredSession>(),
  openStoredSession: vi.fn<typeof Session.openStoredSession>(),
  endStoredSession: vi.fn<typeof Session.endStoredSession>(),
  hasStoredSession: vi.fn<typeof Session.hasStoredSession>(),
}))
vi.mock('@/lib/platform', () => ({ isNativeApp: () => true }))
vi.mock('@/native/load', () => ({ loadSession: async () => session }))
vi.mock('@/lib/api', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/api')>()),
  refresh: vi.fn<() => Promise<never>>(),
  logout: vi.fn<() => Promise<void>>(),
}))

import { ApiError, logout, refresh, type User } from '@/lib/api'
import { useAuthStore } from '@/stores/auth'

// The store in the packaged app: same queue and epochs, other transport.
const USER = { id: 1, email: 'ash@pallet.town' } as User
const opened = (token: string) => ({ access_token: token, user: USER })
const CODE = { code: 'c', codeVerifier: 'v', redirectUri: 'x.y:/auth/callback' }

beforeEach(() => {
  setActivePinia(createPinia())
  vi.resetAllMocks()
  session.endStoredSession.mockResolvedValue(undefined)
})

describe('auth store in the packaged app', () => {
  it('restores from secure storage and never touches the cookie calls', async () => {
    session.refreshStoredSession.mockResolvedValue({ kind: 'session', session: opened('a1') })
    const store = useAuthStore()
    expect(await store.tryRestore()).toBe(true)
    expect(store.accessToken).toBe('a1')
    await store.logout()
    expect(session.endStoredSession).toHaveBeenCalledTimes(1)
    expect(store.isAuthenticated).toBe(false)
    expect(refresh).not.toHaveBeenCalled()
    expect(logout).not.toHaveBeenCalled()
  })

  it('runs one refresh for concurrent callers', async () => {
    session.refreshStoredSession.mockResolvedValue({ kind: 'session', session: opened('a1') })
    const store = useAuthStore()
    await Promise.all([store.refresh(), store.refresh(), store.tryRestore()])
    expect(session.refreshStoredSession).toHaveBeenCalledTimes(1)
  })

  it('keeps the session on no verdict, and drops it when it ended', async () => {
    const store = useAuthStore()
    session.openStoredSession.mockResolvedValue(opened('a1'))
    await store.openAppSession(CODE)
    expect(session.openStoredSession).toHaveBeenCalledWith(CODE)

    session.refreshStoredSession.mockResolvedValueOnce({ kind: 'kept' })
    expect(await store.refresh()).toBe(false)
    expect(store.user).toEqual(USER)
    expect(store.restoreRecoverable).toBe(true)

    session.refreshStoredSession.mockResolvedValueOnce({ kind: 'ended' })
    expect(await store.refresh()).toBe(false)
    expect(store.isAuthenticated).toBe(false)
    expect(store.restoreRecoverable).toBe(false)
  })

  it('signing out during a refresh ends the session that refresh stored', async () => {
    const order: string[] = []
    let finish!: () => void
    session.refreshStoredSession.mockImplementation(
      () =>
        new Promise((resolve) => {
          finish = () => {
            order.push('stored')
            resolve({ kind: 'session', session: opened('a2') })
          }
        }),
    )
    session.endStoredSession.mockImplementation(async () => void order.push('ended'))
    const store = useAuthStore()
    const refreshing = store.refresh()
    await vi.waitFor(() => expect(session.refreshStoredSession).toHaveBeenCalled())
    const leaving = store.logout()
    finish()
    await Promise.all([refreshing, leaving])
    expect(order).toEqual(['stored', 'ended'])
    expect(store.isAuthenticated).toBe(false)
  })

  it('reports a sign-in that failed', async () => {
    session.hasStoredSession.mockResolvedValue(false)
    session.openStoredSession.mockRejectedValue(new ApiError('invalid or expired code', 401))
    const store = useAuthStore()
    await expect(store.openAppSession(CODE)).rejects.toThrow('expired')
    expect(store.isAuthenticated).toBe(false)
    expect(store.restoreRecoverable).toBe(false)
  })

  it('a failed sign-in leaves an earlier stored session to restore', async () => {
    const store = useAuthStore()
    session.refreshStoredSession.mockResolvedValueOnce({ kind: 'kept' })
    await store.tryRestore()
    session.hasStoredSession.mockResolvedValue(true)
    session.openStoredSession.mockRejectedValue(new TypeError('Failed to fetch'))
    await expect(store.openAppSession(CODE)).rejects.toThrow('fetch')
    expect(store.restoreRecoverable).toBe(true)

    session.refreshStoredSession.mockResolvedValue({ kind: 'session', session: opened('a1') })
    expect(await store.tryRestore()).toBe(true)
  })
})
