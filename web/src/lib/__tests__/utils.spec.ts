import { describe, it, expect } from 'vitest'

import { createMemoryHistory, createRouter } from 'vue-router'

import {
  appCallbackRedirectUri,
  loginRedirectQuery,
  loopbackRedirectUri,
  MAX_INTERNAL_PATH_LENGTH,
  safeInternalPath,
} from '../utils'

describe('safeInternalPath', () => {
  it('accepts same-origin paths', () => {
    expect(safeInternalPath('/profile')).toBe('/profile')
    expect(safeInternalPath('/collection?tab=1')).toBe('/collection?tab=1')
  })

  it('rejects open-redirect attempts and non-paths', () => {
    expect(safeInternalPath('//evil.com')).toBeNull()
    expect(safeInternalPath('/\\evil.com')).toBeNull()
    expect(safeInternalPath('/safe/\\evil.com')).toBeNull()
    expect(safeInternalPath('/safe\nnext')).toBeNull()
    expect(safeInternalPath(`/${'a'.repeat(MAX_INTERNAL_PATH_LENGTH)}`)).toBeNull()
    expect(safeInternalPath('https://evil.com')).toBeNull()
    expect(safeInternalPath('profile')).toBeNull()
    expect(safeInternalPath(undefined)).toBeNull()
    expect(safeInternalPath(['/a'])).toBeNull()
  })
})

// A realistic OAuth authorization URL as a hosted MCP client (here Claude) sends it.
const AUTHORIZE_QUERY = new URLSearchParams({
  response_type: 'code',
  client_id: `tcgc_${'0123456789abcdef'.repeat(4)}`,
  redirect_uri: 'https://claude.ai/api/mcp/auth_callback',
  scope: 'read write',
  state: 'Zk3n0yJ1cC1sT9QhVv2xW8bE4aR6mD5gH7jK0pL1oI3uY',
  code_challenge: 'E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM',
  code_challenge_method: 'S256',
  resource: 'https://tcglense.com/api/mcp',
}).toString()

describe('loginRedirectQuery (the sign-in round-trip)', () => {
  it('carries a realistic OAuth authorize URL through login and back, byte for byte', async () => {
    const page = { template: '<div />' }
    const router = createRouter({
      history: createMemoryHistory(),
      routes: [
        { path: '/', component: page },
        { path: '/login', name: 'login', component: page },
        { path: '/oauth/authorize', component: page },
      ],
    })
    await router.push(`/oauth/authorize?${AUTHORIZE_QUERY}`)
    const original = router.currentRoute.value

    // Guard → login (the query the router guard builds) → back (what useAuthSubmit does).
    await router.push({ name: 'login', query: loginRedirectQuery(original.fullPath) })
    const back = safeInternalPath(router.currentRoute.value.query.redirect)
    expect(back).toBe(original.fullPath)
    await router.push(back as string)

    expect(router.currentRoute.value.path).toBe('/oauth/authorize')
    expect(router.currentRoute.value.query).toEqual(original.query)
    expect(router.currentRoute.value.query.redirect_uri).toBe(
      'https://claude.ai/api/mcp/auth_callback',
    )
    expect(router.currentRoute.value.query.scope).toBe('read write')
  })

  it('keeps an authorize URL whose app sent a long state and redirect URI', () => {
    const long = new URLSearchParams({
      client_id: `tcgc_${'a'.repeat(64)}`,
      redirect_uri: `https://app.example.com/${'p'.repeat(1_900)}`,
      state: 's'.repeat(1_500),
    }).toString()
    const fullPath = `/oauth/authorize?${long}`
    expect(fullPath.length).toBeGreaterThan(2_048)
    expect(loginRedirectQuery(fullPath)).toEqual({ redirect: fullPath })
  })

  it('says the path was dropped (rather than silently losing it) past the bound', () => {
    const fullPath = `/oauth/authorize?state=${'s'.repeat(MAX_INTERNAL_PATH_LENGTH)}`
    expect(loginRedirectQuery(fullPath)).toEqual({ redirect_dropped: '1' })
  })
})

describe('loopbackRedirectUri', () => {
  it('accepts http loopback URLs (any port/path)', () => {
    expect(loopbackRedirectUri('http://127.0.0.1:42229/callback')).toBe(
      'http://127.0.0.1:42229/callback',
    )
    expect(loopbackRedirectUri('http://localhost:8081/callback')).toBe(
      'http://localhost:8081/callback',
    )
    expect(loopbackRedirectUri('http://[::1]:5000/cb')).toBe('http://[::1]:5000/cb')
    // Uppercase host normalizes to loopback and is accepted.
    expect(loopbackRedirectUri('http://LOCALHOST:9000/callback')).toBe(
      'http://LOCALHOST:9000/callback',
    )
  })

  it('rejects every off-loopback / off-origin form', () => {
    // Not loopback at all.
    expect(loopbackRedirectUri('http://evil.com/callback')).toBeNull()
    // Credentials trick: the real host is evil.com.
    expect(loopbackRedirectUri('http://localhost@evil.com/callback')).toBeNull()
    // Subdomain trick: host is 127.0.0.1.evil.com.
    expect(loopbackRedirectUri('http://127.0.0.1.evil.com/callback')).toBeNull()
    // https is not allowed (the CLI listens on plain http loopback).
    expect(loopbackRedirectUri('https://127.0.0.1:42229/callback')).toBeNull()
    // Non-http schemes.
    expect(loopbackRedirectUri('javascript:alert(1)')).toBeNull()
    expect(loopbackRedirectUri('file:///etc/passwd')).toBeNull()
    // Protocol-relative and non-URLs.
    expect(loopbackRedirectUri('//127.0.0.1/callback')).toBeNull()
    expect(loopbackRedirectUri('/callback')).toBeNull()
    expect(loopbackRedirectUri('not a url')).toBeNull()
    // Missing / wrong-typed inputs (e.g. a repeated query param arriving as an array).
    expect(loopbackRedirectUri('')).toBeNull()
    expect(loopbackRedirectUri(undefined)).toBeNull()
    expect(loopbackRedirectUri(['http://127.0.0.1/cb'])).toBeNull()
  })
})

describe('appCallbackRedirectUri', () => {
  const SCHEME = 'app.tcglense.mobile:/auth/callback'
  const LINK = 'https://link.tcglense.app/auth/callback'

  it('accepts exactly what the server lists', () => {
    expect(appCallbackRedirectUri(SCHEME, [SCHEME, LINK])).toBe(SCHEME)
    expect(appCallbackRedirectUri(LINK, [SCHEME, LINK])).toBe(LINK)
  })

  it('accepts nothing while the list is empty', () => {
    expect(appCallbackRedirectUri(SCHEME, [])).toBeNull()
  })

  it.each([
    'app.tcglense.mobile:/auth/callback/',
    'app.tcglense.mobile:/auth/Callback',
    'APP.tcglense.mobile:/auth/callback',
    'app.tcglense.mobile:/auth/callback?x=1',
    'app.tcglense.mobile:/auth/callback#x',
    'app.tcglense.mobile://auth/callback',
    ' app.tcglense.mobile:/auth/callback',
    'app.tcglense.mobile.evil:/auth/callback',
    'https://link.tcglense.app.evil.example/auth/callback',
    'https://link.tcglense.app@evil.example/auth/callback',
    'https://evil.example/',
    '//evil.example/',
    '',
  ])('refuses the near miss %j', (raw) => {
    expect(appCallbackRedirectUri(raw, [SCHEME, LINK])).toBeNull()
  })

  it('refuses a value that is not a string', () => {
    expect(appCallbackRedirectUri(undefined, [SCHEME])).toBeNull()
    expect(appCallbackRedirectUri([SCHEME], [SCHEME])).toBeNull()
  })

  it.each([
    'javascript:alert(1)',
    'javascript://x.y/%0aalert(1)',
    'data:text/html,x',
    'blob:https://tcglense.app/x',
    'file:///etc/passwd',
    'vbscript:x',
    'http://evil.example/',
    'intent://x',
    'tcglense:/auth/callback',
  ])('refuses %j even if a server listed it', (raw) => {
    expect(appCallbackRedirectUri(raw, [raw])).toBeNull()
  })
})
