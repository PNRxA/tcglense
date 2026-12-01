import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import {
  ApiError,
  decideOAuthAuthorize,
  listOAuthGrants,
  previewOAuthAuthorize,
  revokeOAuthGrant,
} from '../api'

function fakeResponse(status: number, body: unknown) {
  const text = body === undefined ? '' : JSON.stringify(body)
  return {
    ok: status >= 200 && status < 300,
    status,
    text: () => Promise.resolve(text),
  } as Response
}

const fetchMock = vi.fn<typeof fetch>()

beforeEach(() => {
  vi.stubGlobal('fetch', fetchMock)
  fetchMock.mockReset()
})

afterEach(() => {
  vi.unstubAllGlobals()
})

function lastCall(): { url: string; init: RequestInit } {
  const { calls } = fetchMock.mock
  const call = calls[calls.length - 1]
  if (!call) throw new Error('fetch was not called')
  return { url: String(call[0]), init: (call[1] ?? {}) as RequestInit }
}

function header(init: RequestInit, name: string): string | undefined {
  return (init.headers as Record<string, string>)[name]
}

const PARAMS = {
  client_id: 'tcgc_abc',
  redirect_uri: 'https://claude.ai/api/mcp/auth_callback',
  response_type: 'code',
  scope: 'read write',
  state: 'xyz',
  code_challenge: 'E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM',
  code_challenge_method: 'S256',
  resource: 'https://tcglense.com/api/mcp',
}

describe('oauth api client', () => {
  it('previews with a session-authed POST of the raw parameters', async () => {
    const preview = { kind: 'redirect', redirect_to: 'https://claude.ai/cb?error=invalid_scope' }
    fetchMock.mockResolvedValueOnce(fakeResponse(200, preview))

    await expect(previewOAuthAuthorize('tok', PARAMS)).resolves.toEqual(preview)

    const { url, init } = lastCall()
    expect(url).toBe('/api/oauth/authorize/preview')
    expect(init.method).toBe('POST')
    expect(header(init, 'Authorization')).toBe('Bearer tok')
    expect(JSON.parse(String(init.body))).toEqual(PARAMS)
  })

  it('posts the decision (with any scope downgrade) to /api/oauth/authorize', async () => {
    fetchMock.mockResolvedValueOnce(fakeResponse(200, { redirect_to: 'https://claude.ai/cb' }))

    const body = { ...PARAMS, decision: 'approve' as const, granted_scope: 'read' }
    await expect(decideOAuthAuthorize('tok', body)).resolves.toEqual({
      redirect_to: 'https://claude.ai/cb',
    })

    const { url, init } = lastCall()
    expect(url).toBe('/api/oauth/authorize')
    expect(init.method).toBe('POST')
    expect(JSON.parse(String(init.body))).toEqual(body)
  })

  it('surfaces a 400 as an ApiError carrying the server message', async () => {
    fetchMock.mockResolvedValueOnce(fakeResponse(400, { error: 'unknown client' }))

    const err = await previewOAuthAuthorize('tok', PARAMS).catch((e: unknown) => e)
    expect(err).toBeInstanceOf(ApiError)
    expect((err as ApiError).status).toBe(400)
    expect((err as ApiError).message).toBe('unknown client')
  })

  it('lists grants with a GET and revokes one with a DELETE', async () => {
    fetchMock.mockResolvedValueOnce(fakeResponse(200, { data: [] }))
    await expect(listOAuthGrants('tok')).resolves.toEqual({ data: [] })
    expect(lastCall().url).toBe('/api/auth/oauth-grants')
    expect(lastCall().init.method).toBe('GET')
    expect(header(lastCall().init, 'Authorization')).toBe('Bearer tok')

    fetchMock.mockResolvedValueOnce(fakeResponse(204, undefined))
    await expect(revokeOAuthGrant('tok', 7)).resolves.toBeUndefined()
    expect(lastCall().url).toBe('/api/auth/oauth-grants/7')
    expect(lastCall().init.method).toBe('DELETE')
  })
})
