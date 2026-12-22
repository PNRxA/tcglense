import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { Router } from 'vue-router'

const mocks = vi.hoisted(() => ({
  stored: new Map<string, string>(),
  open: vi.fn<(options: { url: string }) => Promise<void>>(),
  close: vi.fn<() => Promise<void>>(),
  getConfig: vi.fn<() => Promise<unknown>>(),
  openAppSession: vi.fn<(args: unknown) => Promise<void>>(),
  replace: vi.fn<(path: string) => Promise<void>>(),
}))
vi.mock('../secureValue', () => ({
  secureValue: (key: string) => ({
    read: async () => mocks.stored.get(key) ?? null,
    write: async (value: string) => void mocks.stored.set(key, value),
    clear: async () => void mocks.stored.delete(key),
  }),
}))
vi.mock('@capacitor/browser', () => ({ Browser: { open: mocks.open, close: mocks.close } }))
vi.mock('@capacitor/app', () => ({ App: { getInfo: async () => ({ id: 'com.example.app' }) } }))
vi.mock('@/lib/api', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/api')>()),
  getConfig: mocks.getConfig,
}))
vi.mock('@/stores/auth', () => ({
  useAuthStore: () => ({ openAppSession: mocks.openAppSession }),
}))

import { ApiError } from '@/lib/api'
import { setPublicSiteUrl } from '@/lib/siteUrl'
import { cancelSignIn, handleAppUrl, reopenSignIn, signInPhase, startSignIn } from '../signIn'

const CALLBACK = 'com.example.app:/auth/callback'
const handle = (url: string) => handleAppUrl(url, { replace: mocks.replace } as unknown as Router)
const opened = () => new URL(mocks.open.mock.lastCall![0].url)
const stateOf = (url: URL) => url.searchParams.get('state')

beforeEach(() => {
  vi.useRealTimers()
  mocks.stored.clear()
  mocks.open.mockReset().mockResolvedValue(undefined)
  mocks.close.mockReset().mockResolvedValue(undefined)
  mocks.replace.mockReset().mockResolvedValue(undefined)
  mocks.openAppSession.mockReset().mockResolvedValue(undefined)
  mocks.getConfig.mockReset().mockResolvedValue({ app_auth_redirect_uris: [CALLBACK] })
  setPublicSiteUrl('https://site.example')
  signInPhase.value = { kind: 'idle' }
})

describe('startSignIn', () => {
  it('opens the site’s page and keeps the verifier on the device', async () => {
    await startSignIn({ returnTo: '/decks/mtg' })
    expect(opened().origin + opened().pathname).toBe('https://site.example/cli-login')
    expect(opened().searchParams.get('redirect_uri')).toBe(CALLBACK)
    expect(signInPhase.value.kind).toBe('waiting')
    const pending = JSON.parse(mocks.stored.get('pending_sign_in')!)
    expect(opened().href).not.toContain(pending.codeVerifier)
  })

  it('sends a new user to sign-up, which returns to the same page', async () => {
    await startSignIn({ register: true })
    expect(opened().pathname).toBe('/register')
    const consent = new URL(opened().searchParams.get('redirect')!, 'https://site.example')
    expect(consent.pathname).toBe('/cli-login')
    await handle(`${CALLBACK}?code=c&state=${stateOf(consent)}`)
    expect(mocks.openAppSession).toHaveBeenCalledTimes(1)
  })

  it('says so when the server does not list this app, and opens nothing', async () => {
    mocks.getConfig.mockResolvedValue({ app_auth_redirect_uris: [] })
    await startSignIn({})
    expect(signInPhase.value).toMatchObject({ kind: 'failed' })
    expect(mocks.open).not.toHaveBeenCalled()
  })

  it('says so when offline', async () => {
    mocks.getConfig.mockRejectedValue(new TypeError('Failed to fetch'))
    await startSignIn({})
    expect(signInPhase.value).toMatchObject({ message: expect.stringContaining('connection') })
  })

  it('says so without Web Crypto', async () => {
    vi.stubGlobal('crypto', {})
    await startSignIn({})
    vi.unstubAllGlobals()
    expect(signInPhase.value).toMatchObject({ message: expect.stringContaining('too old') })
    expect(mocks.open).not.toHaveBeenCalled()
  })
})

describe('reopenSignIn', () => {
  it('shows the same sign-up page, so the emailed link still answers', async () => {
    await startSignIn({ register: true })
    const first = opened().href
    await reopenSignIn()
    expect(mocks.open).toHaveBeenCalledTimes(2)
    expect(opened().href).toBe(first)
    const consent = new URL(opened().searchParams.get('redirect')!, 'https://site.example')
    await handle(`${CALLBACK}?code=c&state=${stateOf(consent)}`)
    expect(mocks.openAppSession).toHaveBeenCalledTimes(1)
  })

  it('starts the same kind again once the pending one is too old', async () => {
    await startSignIn({ register: true })
    const first = opened().href
    vi.useFakeTimers({ now: Date.now() + 25 * 60 * 60 * 1000 })
    await reopenSignIn()
    expect(opened().pathname).toBe('/register')
    expect(opened().href).not.toBe(first)
  })
})

describe('a start that was replaced', () => {
  /** Hold the config answer back until told. */
  function slowConfig() {
    let answer!: () => void
    mocks.getConfig.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          answer = () => resolve({ app_auth_redirect_uris: [CALLBACK] })
        }),
    )
    return () => answer()
  }

  it('stops when cancelled', async () => {
    const answer = slowConfig()
    const start = startSignIn({})
    await vi.waitFor(() => expect(mocks.getConfig).toHaveBeenCalled())
    expect(signInPhase.value.kind).toBe('starting')
    await cancelSignIn()
    answer()
    await start
    expect(mocks.open).not.toHaveBeenCalled()
    expect(mocks.stored.size).toBe(0)
    expect(signInPhase.value.kind).toBe('idle')
  })

  it('opens one browser page when started twice', async () => {
    const answer = slowConfig()
    const first = startSignIn({})
    await vi.waitFor(() => expect(mocks.getConfig).toHaveBeenCalled())
    await startSignIn({ register: true })
    answer()
    await first
    expect(mocks.open).toHaveBeenCalledTimes(1)
    expect(opened().pathname).toBe('/register')
  })
})

describe('handleAppUrl', () => {
  async function started(returnTo?: string) {
    await startSignIn({ returnTo })
    return `${CALLBACK}?code=the-code&state=${stateOf(opened())}`
  }

  it('spends the code with the same redirect URI, closes the browser and returns', async () => {
    const url = await started('/decks/mtg')
    const { codeVerifier } = JSON.parse(mocks.stored.get('pending_sign_in')!)
    await handle(url)
    expect(mocks.openAppSession).toHaveBeenCalledWith({
      code: 'the-code',
      codeVerifier,
      redirectUri: CALLBACK,
    })
    expect(mocks.close).toHaveBeenCalled()
    expect(mocks.replace).toHaveBeenCalledWith('/decks/mtg')
    expect(signInPhase.value.kind).toBe('idle')
  })

  it('handles a URL reported twice once', async () => {
    const url = await started()
    await Promise.all([handle(url), handle(url)])
    expect(mocks.openAppSession).toHaveBeenCalledTimes(1)
  })

  it('ignores a callback when nothing is pending or the state is not ours', async () => {
    await handle(`${CALLBACK}?code=c&state=s`)
    const url = await started()
    await handle(`${CALLBACK}?code=attacker&state=other`)
    await handle('com.example.app:/somewhere/else')
    expect(mocks.openAppSession).not.toHaveBeenCalled()
    await handle(url)
    expect(mocks.openAppSession).toHaveBeenCalledTimes(1)
  })

  it('ignores the answer to a sign-in that was cancelled or is too old', async () => {
    const cancelled = await started()
    await cancelSignIn()
    await handle(cancelled)
    const old = await started()
    vi.useFakeTimers({ now: Date.now() + 25 * 60 * 60 * 1000 })
    await handle(old)
    expect(mocks.openAppSession).not.toHaveBeenCalled()
  })

  it('reports a refusal in the browser', async () => {
    const url = await started()
    await handle(url.replace('code=the-code', 'error=access_denied'))
    expect(signInPhase.value).toEqual({ kind: 'failed', message: 'Sign-in was cancelled.' })
    expect(mocks.openAppSession).not.toHaveBeenCalled()
  })

  it('reports an expired code', async () => {
    mocks.openAppSession.mockRejectedValue(new ApiError('invalid or expired code', 401))
    await handle(await started())
    expect(signInPhase.value).toMatchObject({ message: expect.stringContaining('expired') })
    expect(mocks.replace).not.toHaveBeenCalled()
  })

  it('never returns to another site', async () => {
    await handle(await started('//evil.example'))
    expect(mocks.replace).toHaveBeenCalledWith('/')
  })
})
