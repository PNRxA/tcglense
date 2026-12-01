import { describe, expect, it } from 'vitest'

import {
  accessDescriptions,
  authorizeParamsFromQuery,
  grantAccessLabel,
  resourceKindConsentLine,
  resourceKindLabel,
  requestsWrite,
  safeClientRedirect,
} from '../oauthConsent'

describe('safeClientRedirect', () => {
  it('accepts absolute https and http URLs', () => {
    expect(safeClientRedirect('https://claude.ai/api/mcp/auth_callback?code=abc&state=x')).toBe(
      'https://claude.ai/api/mcp/auth_callback?code=abc&state=x',
    )
    expect(safeClientRedirect('http://127.0.0.1:51234/callback?error=access_denied')).toBe(
      'http://127.0.0.1:51234/callback?error=access_denied',
    )
    expect(safeClientRedirect('HTTPS://Example.com/cb')).toBe('https://example.com/cb')
  })

  it('rejects script, data and every other scheme', () => {
    expect(safeClientRedirect('javascript:alert(1)')).toBeNull()
    expect(safeClientRedirect('JavaScript:alert(1)')).toBeNull()
    // The URL parser strips tabs/newlines, so an obfuscated scheme is still javascript:.
    expect(safeClientRedirect('java\tscript:alert(1)')).toBeNull()
    expect(safeClientRedirect(' javascript:alert(1)')).toBeNull()
    expect(safeClientRedirect('data:text/html,<script>alert(1)</script>')).toBeNull()
    expect(safeClientRedirect('vbscript:msgbox(1)')).toBeNull()
    expect(safeClientRedirect('file:///etc/passwd')).toBeNull()
    expect(safeClientRedirect('ftp://example.com/')).toBeNull()
    expect(safeClientRedirect('myapp://callback?code=1')).toBeNull()
  })

  it('rejects relative and protocol-relative references', () => {
    expect(safeClientRedirect('/profile')).toBeNull()
    expect(safeClientRedirect('callback?code=1')).toBeNull()
    expect(safeClientRedirect('//evil.example/cb')).toBeNull()
    expect(safeClientRedirect('?code=1')).toBeNull()
  })

  it('rejects malformed and non-string input', () => {
    expect(safeClientRedirect('')).toBeNull()
    expect(safeClientRedirect('https://')).toBeNull()
    expect(safeClientRedirect('http://[::1')).toBeNull()
    expect(safeClientRedirect('not a url')).toBeNull()
    expect(safeClientRedirect(undefined)).toBeNull()
    expect(safeClientRedirect(null)).toBeNull()
    expect(safeClientRedirect(42)).toBeNull()
    expect(safeClientRedirect(['https://example.com'])).toBeNull()
  })
})

describe('authorizeParamsFromQuery', () => {
  it('lifts exactly the eight authorization parameters, verbatim', () => {
    expect(
      authorizeParamsFromQuery({
        client_id: 'tcgc_abc',
        redirect_uri: 'https://claude.ai/api/mcp/auth_callback',
        response_type: 'code',
        scope: 'read write',
        state: '  spaced state  ',
        code_challenge: 'E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM',
        code_challenge_method: 'S256',
        resource: 'https://tcglense.com/api/mcp',
        prompt: 'consent',
        redirect: '/elsewhere',
      }),
    ).toEqual({
      client_id: 'tcgc_abc',
      redirect_uri: 'https://claude.ai/api/mcp/auth_callback',
      response_type: 'code',
      scope: 'read write',
      state: '  spaced state  ',
      code_challenge: 'E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM',
      code_challenge_method: 'S256',
      resource: 'https://tcglense.com/api/mcp',
    })
  })

  it('takes the first value of a repeated parameter and skips value-less ones', () => {
    expect(
      authorizeParamsFromQuery({ client_id: ['first', 'second'], scope: null, state: [null] }),
    ).toEqual({ client_id: 'first' })
  })

  it('keeps an empty value as an empty string (the server decides what it means)', () => {
    expect(authorizeParamsFromQuery({ scope: '' })).toEqual({ scope: '' })
    expect(authorizeParamsFromQuery({})).toEqual({})
  })
})

describe('scope helpers', () => {
  it('detects a write request', () => {
    expect(requestsWrite(['read', 'write'])).toBe(true)
    expect(requestsWrite(['read'])).toBe(false)
    expect(requestsWrite([])).toBe(false)
  })

  it('labels a granted scope', () => {
    expect(grantAccessLabel('read write')).toBe('Read and modify')
    expect(grantAccessLabel('read')).toBe('Read-only')
  })
})

describe('resource-kind wording', () => {
  it('says how each kind of app connects, on the consent page and in the list', () => {
    expect(resourceKindConsentLine('mcp')).toBe('It will connect as an AI assistant (MCP).')
    expect(resourceKindConsentLine('api')).toBe('It will use the TCGLense API on your behalf.')
    expect(resourceKindLabel('mcp')).toBe('Assistant (MCP)')
    expect(resourceKindLabel('api')).toBe('API app')
  })

  it('describes access by what each resource reaches', () => {
    // The MCP server's tools cover the collection, wish list and catalog only.
    expect(accessDescriptions('mcp').read).not.toContain('decks')
    expect(accessDescriptions('mcp').write).not.toContain('decks')
    // An API app reaches every route an API key does, decks included.
    expect(accessDescriptions('api').read).toContain('decks')
    expect(accessDescriptions('api').write).toContain('decks')
  })
})
