import { beforeEach, describe, expect, it, vi, type Mock } from 'vitest'
import type * as AppSession from '@/lib/api/appSession'
import type { SecureValue } from '../secureValue'

vi.mock('@aparajita/capacitor-secure-storage', () => ({
  KeychainAccess: {},
  SecureStorage: {},
  StorageError: class extends Error {},
  StorageErrorType: {},
}))
vi.mock('@/lib/api/appSession', async (importOriginal) => ({
  ...(await importOriginal<typeof AppSession>()),
  exchangeAppCode: vi.fn<typeof AppSession.exchangeAppCode>(),
  refreshAppSession: vi.fn<typeof AppSession.refreshAppSession>(),
  logoutAppSession: vi.fn<typeof AppSession.logoutAppSession>(),
}))

import { ApiError, type User } from '@/lib/api'
import { exchangeAppCode, logoutAppSession, refreshAppSession } from '@/lib/api/appSession'
import {
  endStoredSession,
  hasStoredSession,
  openStoredSession,
  refreshStoredSession,
  sessionNotice,
} from '../session'

const USER = { id: 1, email: 'ash@pallet.town' } as User
const answer = (n: number) => ({ access_token: `a${n}`, refresh_token: `r${n}`, user: USER })
// The codes are spelled out, not imported: they are what installed apps depend on. The message is
// deliberately not the server's, since nothing may branch on it.
const refused = (code: string) => new ApiError('reworded', 401, code)

interface FakeStore extends SecureValue {
  value: string | null
}

function fakeStore(initial: string | null) {
  const held: FakeStore = {
    value: initial,
    read: async () => held.value,
    write: async (value) => {
      held.value = value
    },
    clear: async () => {
      held.value = null
    },
  }
  vi.spyOn(held, 'read')
  vi.spyOn(held, 'write')
  vi.spyOn(held, 'clear')
  return held as FakeStore & { [K in keyof SecureValue]: Mock<SecureValue[K]> }
}

beforeEach(() => {
  vi.mocked(refreshAppSession).mockReset()
  vi.mocked(exchangeAppCode).mockReset()
  vi.mocked(logoutAppSession).mockReset().mockResolvedValue(undefined)
  sessionNotice.value = null
})

describe('refreshStoredSession', () => {
  it('sends nothing when nothing is stored', async () => {
    expect(await refreshStoredSession(fakeStore(null))).toEqual({ kind: 'none' })
    expect(refreshAppSession).not.toHaveBeenCalled()
  })

  it('has stored the rotated token by the time it answers', async () => {
    const store = fakeStore('r1')
    vi.mocked(refreshAppSession).mockResolvedValue(answer(2))
    let finishWrite!: () => void
    store.write.mockImplementationOnce(
      (value) =>
        new Promise((resolve) => {
          finishWrite = () => {
            store.value = value
            resolve()
          }
        }),
    )
    let settled = false
    const refreshing = refreshStoredSession(store).finally(() => (settled = true))
    await vi.waitFor(() => expect(store.write).toHaveBeenCalledWith('r2'))
    await new Promise((resolve) => setTimeout(resolve))
    expect(settled).toBe(false)
    finishWrite()
    expect(await refreshing).toEqual({
      kind: 'session',
      session: { access_token: 'a2', user: USER },
    })
    expect(store.value).toBe('r2')
  })

  it.each([
    ['offline', new TypeError('Failed to fetch')],
    ['a timeout', new ApiError('Request timed out', 408)],
    ['a server error', new ApiError('boom', 500)],
    ['a rate limit', new ApiError('slow down', 429)],
    ['a 401 with no code', new ApiError('blocked by proxy', 401)],
    ['a 401 with only the message', new ApiError('invalid refresh token', 401)],
    ['a 401 with an unknown code', new ApiError('no', 401, 'refresh_something_new')],
    ['a known code on another status', new ApiError('no', 503, 'refresh_invalid')],
  ])('keeps the token on %s', async (_name, error) => {
    const store = fakeStore('r1')
    vi.mocked(refreshAppSession).mockRejectedValue(error)
    expect(await refreshStoredSession(store)).toEqual({ kind: 'kept' })
    expect(refreshAppSession).toHaveBeenCalledTimes(1)
    expect(store.value).toBe('r1')
    expect(sessionNotice.value).toBeNull()
  })

  it('superseded: uses a newer stored token if there is one', async () => {
    const store = fakeStore('r1')
    vi.mocked(refreshAppSession)
      .mockImplementationOnce(async () => {
        store.value = 'r2'
        throw refused('refresh_superseded')
      })
      .mockResolvedValueOnce(answer(3))
    expect((await refreshStoredSession(store)).kind).toBe('session')
    expect(vi.mocked(refreshAppSession).mock.calls).toEqual([['r1'], ['r2']])
    expect(store.value).toBe('r3')
  })

  it('superseded with nothing newer: ends the session and never replays the token', async () => {
    const store = fakeStore('r1')
    vi.mocked(refreshAppSession).mockRejectedValue(refused('refresh_superseded'))
    expect(await refreshStoredSession(store)).toEqual({ kind: 'ended' })
    expect(refreshAppSession).toHaveBeenCalledTimes(1)
    expect(store.value).toBeNull()
    expect(sessionNotice.value).toContain('signed out')
  })

  it('invalid: clears storage and ends the session', async () => {
    const store = fakeStore('r1')
    vi.mocked(refreshAppSession).mockRejectedValue(refused('refresh_invalid'))
    expect(await refreshStoredSession(store)).toEqual({ kind: 'ended' })
    expect(store.value).toBeNull()
  })

  it('missing: keeps the token and says the server is the problem', async () => {
    const store = fakeStore('r1')
    vi.mocked(refreshAppSession).mockRejectedValue(refused('refresh_missing'))
    expect(await refreshStoredSession(store)).toEqual({ kind: 'kept' })
    expect(store.value).toBe('r1')
    expect(sessionNotice.value).toContain('not accepting')
  })

  it('retries a failed write once', async () => {
    const store = fakeStore('r1')
    store.write.mockRejectedValueOnce(new Error('busy'))
    vi.mocked(refreshAppSession).mockResolvedValue(answer(2))
    expect((await refreshStoredSession(store)).kind).toBe('session')
    expect(store.value).toBe('r2')
  })

  it('a token that cannot be stored is revoked, not used', async () => {
    const store = fakeStore('r1')
    store.write.mockRejectedValue(new Error('no space'))
    vi.mocked(refreshAppSession).mockResolvedValue(answer(2))
    expect(await refreshStoredSession(store)).toEqual({ kind: 'ended' })
    expect(logoutAppSession).toHaveBeenCalledWith('r2')
    expect(store.value).toBeNull()
    expect(sessionNotice.value).toContain('could not be saved')
  })

  it('unreadable storage is no verdict', async () => {
    const store = fakeStore('r1')
    store.read.mockRejectedValue(new Error('locked'))
    expect(await refreshStoredSession(store)).toEqual({ kind: 'kept' })
    expect(store.clear).not.toHaveBeenCalled()
  })
})

describe('openStoredSession', () => {
  const args = { code: 'c', codeVerifier: 'v', redirectUri: 'x.y:/auth/callback' }

  it('stores the token and never hands it out', async () => {
    const store = fakeStore(null)
    vi.mocked(exchangeAppCode).mockResolvedValue(answer(1))
    expect(await openStoredSession(args, store)).toEqual({ access_token: 'a1', user: USER })
    expect(exchangeAppCode).toHaveBeenCalledWith(args)
    expect(store.value).toBe('r1')
  })

  it('fails and revokes when the token cannot be stored', async () => {
    const store = fakeStore(null)
    store.write.mockRejectedValue(new Error('no'))
    vi.mocked(exchangeAppCode).mockResolvedValue(answer(1))
    await expect(openStoredSession(args, store)).rejects.toThrow('could not save')
    expect(logoutAppSession).toHaveBeenCalledWith('r1')
  })
})

describe('endStoredSession', () => {
  it('forgets the token even when the server cannot be told', async () => {
    const store = fakeStore('r1')
    let storedAtRevoke: string | null = 'unset'
    vi.mocked(logoutAppSession).mockImplementation(async () => {
      storedAtRevoke = store.value
      throw new TypeError('offline')
    })
    await expect(endStoredSession(store)).rejects.toThrow('offline')
    expect(logoutAppSession).toHaveBeenCalledWith('r1')
    expect(storedAtRevoke).toBeNull()
  })
})

it('hasStoredSession counts a store that cannot be read', async () => {
  expect(await hasStoredSession(fakeStore('r1'))).toBe(true)
  expect(await hasStoredSession(fakeStore(null))).toBe(false)
  const store = fakeStore('r1')
  store.read.mockRejectedValue(new Error('locked'))
  expect(await hasStoredSession(store)).toBe(true)
})
