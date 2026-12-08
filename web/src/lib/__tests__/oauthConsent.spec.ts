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

  const levelText = (level: { lead: string; items: readonly string[] }) =>
    [level.lead, ...level.items].join(' ')

  it('describes an assistant (MCP) by its tools: holdings, decks, folders, analysis, life counter', () => {
    const mcp = accessDescriptions('mcp')
    expect(mcp.read.lead).toBe(
      'View your collection and wish list (cards and sealed products), your decks, deck ' +
        'folders, deck analysis, life-counter games and deck win/loss records, and search ' +
        'the card catalog, preconstructed decks and sealed products.',
    )
    expect(mcp.write.lead).toBe(
      'Add and remove cards and sealed products in your collection and wish list, add ' +
        'every card of one of your decks or a preconstructed deck to your collection, ' +
        'create, edit and delete your decks and deck folders, move decks between folders, ' +
        'and start, update and finish life-counter games.',
    )
    expect(mcp.read.items).toEqual([])
    expect(mcp.write.items).toEqual([])
    const read = levelText(mcp.read)
    const write = levelText(mcp.write)
    // The deck reads (list_decks / get_deck), list_deck_folders and get_deck_analysis are
    // covered, and so are the sealed products the user holds (get_product_holdings /
    // list_product_holdings) beside the precon and sealed-product catalog reads.
    expect(read).toContain('decks')
    expect(read).toContain('your decks')
    expect(read).toContain('deck folders')
    expect(read).toContain('deck analysis')
    expect(read).toContain('sealed products')
    expect(read).toContain('wish list (cards and sealed products)')
    // search_keywords / list_releases read the public catalog's glossary and release calendar.
    expect(read).toContain('search the card catalog')
    // add_cards / remove_cards and their sealed twins add_products / remove_products.
    expect(write).toContain(
      'Add and remove cards and sealed products in your collection and wish list',
    )
    // add_deck_to_collection, for one of the user's decks or a published precon.
    expect(write).toContain(
      'add every card of one of your decks or a preconstructed deck to your collection',
    )
    // The deck, section and printing-swap tools ("edit"), and the folder tools.
    expect(write).toContain('delete your decks')
    expect(write).toContain('create, edit and delete your decks and deck folders')
    expect(write).toContain('move decks between folders')
    // The life-counter tools: list_life_games / get_life_game and get_deck_records read;
    // start_life_game / change_life / undo_life_change / finish_life_game write.
    expect(read).toContain('life-counter games')
    expect(read).toContain('win/loss records')
    expect(write).toContain('start, update and finish life-counter games')
    // Powers the MCP tools do not have stay out: no publishing, imports or account changes.
    for (const absent of ['public', 'import', 'email', 'username']) {
      expect(read.toLowerCase()).not.toContain(absent)
      expect(write.toLowerCase()).not.toContain(absent)
    }
  })

  it('describes an API app by every power an API key has (AuthUser / WritableUser)', () => {
    const api = accessDescriptions('api')
    const read = levelText(api.read)
    // GET /api/auth/me returns the email; collection, wish list, sealed, decks, life counter.
    for (const covered of [
      'email address',
      'username and display settings',
      'collection, wish list and sealed products',
      'sharing settings',
      'decks and deck folders',
      'life-counter games',
      'search the card catalog',
    ]) {
      expect(read).toContain(covered)
    }
    const write = levelText(api.write)
    for (const covered of [
      'cards and sealed products in your collection and wish list',
      'replace it entirely',
      'Create, edit, copy and delete decks',
      'Change your username and display settings',
      'Make your collection, wish list or decks public',
      'life-counter games',
    ]) {
      expect(write).toContain(covered)
    }
    // Short enough for the consent card on a phone.
    expect(api.read.items.length).toBeLessThanOrEqual(5)
    expect(api.write.items.length).toBeLessThanOrEqual(6)
  })
})
