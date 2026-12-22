import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { cliAuthorize, refresh } from '../api'
import { exchangeAppCode, logoutAppSession, refreshAppSession } from '../api/appSession'

const fetchMock = vi.fn<(url: string, init: RequestInit) => Promise<Response>>()

beforeEach(() => {
  fetchMock.mockReset().mockImplementation(async () => new Response('{}', { status: 200 }))
  vi.stubGlobal('fetch', fetchMock)
})
afterEach(() => vi.unstubAllGlobals())

function lastCall() {
  const [url, init] = fetchMock.mock.lastCall!
  return { url, init, body: init.body === undefined ? undefined : JSON.parse(String(init.body)) }
}

describe('the app session calls', () => {
  it('carry the token in the body and never a cookie', async () => {
    await exchangeAppCode({ code: 'c', codeVerifier: 'v', redirectUri: 'a.b:/cb' })
    expect(lastCall()).toMatchObject({
      url: '/api/auth/cli/token',
      init: { method: 'POST', credentials: 'omit' },
      body: { code: 'c', code_verifier: 'v', redirect_uri: 'a.b:/cb' },
    })

    await refreshAppSession('r1')
    expect(lastCall()).toMatchObject({
      url: '/api/auth/refresh',
      init: { method: 'POST', credentials: 'omit' },
      body: { refresh_token: 'r1' },
    })

    fetchMock.mockImplementation(async () => new Response(null, { status: 204 }))
    await logoutAppSession('r2')
    expect(lastCall()).toMatchObject({
      url: '/api/auth/logout',
      init: { method: 'POST', credentials: 'omit' },
      body: { refresh_token: 'r2' },
    })
  })
})

describe('the website', () => {
  it('still refreshes with the cookie and no body', async () => {
    await refresh()
    const { init } = lastCall()
    expect(init.credentials).toBe('include')
    expect(init.body).toBeUndefined()
  })

  it('names a redirect_uri only when authorizing the app', async () => {
    await cliAuthorize('t', { code_challenge: 'x', client_name: 'laptop' })
    expect(lastCall().body).toEqual({ code_challenge: 'x', client_name: 'laptop' })
    await cliAuthorize('t', { code_challenge: 'x', redirect_uri: 'a.b:/cb' })
    expect(lastCall().body).toEqual({
      code_challenge: 'x',
      client_name: null,
      redirect_uri: 'a.b:/cb',
    })
  })
})
