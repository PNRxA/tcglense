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

  it('describes an assistant (MCP) by its tools, every family of them', () => {
    const mcp = accessDescriptions('mcp')
    expect(mcp.read.lead).toBe(
      'View your cards, decks, binders, games and price alerts, and browse the catalog:',
    )
    expect(mcp.write.lead).toBe(
      'Change your cards, decks, binders, games, sharing and price alerts:',
    )
    const read = levelText(mcp.read)
    const write = levelText(mcp.write)
    // get_holdings / list_holdings / get_holdings_analysis (summary, sets, breakdown, value
    // history / change / movers), the sealed get_product_holdings / list_product_holdings, and
    // get_buildable_precons (with get_needed_cards / get_buy_list's `precon`).
    for (const covered of [
      'Your collection and wish list (cards and sealed products)',
      'set completion',
      'value history and price movers',
      'how much of each preconstructed deck you already own',
    ]) {
      expect(read).toContain(covered)
    }
    // list_decks / get_deck / list_deck_folders / get_deck_analysis, compare_decks,
    // get_needed_cards, get_buy_list, find_decks_with_card, get_shared_cards.
    expect(read).toContain('Your decks and deck folders, with their analysis, comparisons')
    expect(read).toContain('the cards they still need or share between them, and buy lists')
    // list_binders / get_binder (pages and reserved gaps), find_binders_with_card, and
    // get_buy_list with a binder (its gaps to buy).
    expect(read).toContain(
      'your binders — their pages, the gaps left for cards and a buy list of those gaps',
    )
    // list_deck_snapshots (and compare_decks against a snapshot).
    expect(read).toContain('saved versions')
    // export_holdings / export_deck and get_import_job.
    expect(read).toContain('Exports of your collection, wish list and decks')
    expect(read).toContain('the progress of your imports')
    // list_life_games / get_life_game, get_deck_records, list_leagues / get_league.
    expect(read).toContain('life-counter games')
    expect(read).toContain('leagues and standings')
    expect(read).toContain('win/loss records')
    // get_account (username, handle, display currency), get_sharing and list_price_alerts.
    expect(read).toContain(
      'Your username and display currency, what you share publicly, and your price alerts',
    )
    // get_public_profile and every tool's `handle` argument: other players' public pages.
    expect(read).toContain(
      'Other players’ public profiles, collections, wish lists, sealed products and decks',
    )
    // The catalog: get_card, list_sets / get_set, the sealed and precon reads, list_releases.
    expect(read).toContain('rulings, sets, sealed products, preconstructed decks')
    expect(read).toContain('release dates')

    // add_cards / remove_cards / change_card_printings / add_products / remove_products,
    // add_deck_to_collection.
    expect(write).toContain(
      'Add, change and remove cards and sealed products in your collection and wish list',
    )
    expect(write).toContain('every card of a deck or preconstructed deck')
    // add_binder_gaps_to_wish_list, and fill_binder_gaps (copies from the collection into a
    // linked binder's reserved gaps — it adds nothing to the collection).
    expect(write).toContain('a binder’s gaps (added to your wish list)')
    expect(write).toContain('fill a binder’s gaps with cards from your collection')
    // The high-risk powers are named outright, never folded into a vaguer phrase:
    // import_collection's replace mode,
    expect(write).toContain('replace it, removing every card not in the import')
    // delete_deck / delete_deck_folder (and import_deck / copy_deck, incl. a public deck),
    expect(write).toContain('Create, import, copy, edit and delete decks and deck folders')
    expect(write).toContain('copies of other players’ public decks')
    // create_deck's from_opening (issue #763): a deck saved from a simulated opening.
    expect(write).toContain('decks saved from a simulated pack opening')
    // snapshot_deck / restore_deck_snapshot — which overwrites a deck — / delete_deck_snapshot,
    expect(write).toContain('save, restore and delete saved versions of a deck')
    expect(write).toContain('restoring one replaces the deck’s cards')
    // set_sharing — publishing,
    expect(write).toContain('Make your collection, wish list or decks public')
    expect(write).toContain('visible to anyone on the internet')
    // delete_life_game and the player tools,
    expect(write).toContain('Record, edit and delete life-counter games and their players')
    // the league tools — create / update (finish, reopen) / delete_league, the roster tools,
    // pair_league_round, add_league_match (attach included), delete_ / start_league_match,
    expect(write).toContain('create, run and delete leagues')
    expect(write).toContain('their players, pairings and tables, starting a table’s game')
    // create_price_alert / update_price_alert / delete_price_alert.
    expect(write).toContain('Create, change and delete price alerts')
    // join_play_room / load_play_deck / play_action / leave_play_room: a seat of its own.
    expect(write).toContain('take a seat of its own at your online play tables')
    // get_play_table: the assistant seat's view only — and the deck seal: while it sits at a
    // table that has not finished, no tool reads a deck loaded at another seat (mcp/seal.rs).
    expect(read).toContain(
      'online play tables you seat it at — at the table only what its own seat may see, ' +
        'and, while that game is on, none of your decks loaded at the other seats',
    )
    // Qualified, not overclaimed: the precon exception and the idle bound are said.
    expect(read).toContain('a precon is public, and a table idle for 12 hours releases them')
    expect(read).not.toContain('it can still read your decklists')

    // What no tool can do is said plainly, once, for either level.
    for (const absent of [
      'email address',
      'account settings or password',
      'API keys or connected apps',
      'where your alerts are sent',
      'play your own seat at a play table',
      'hidden cards',
      'photo scanning',
    ]) {
      expect(mcp.notGranted).toContain(absent)
    }
    // Never overclaimed: its seat does see a hidden card shown to it (a hand card shown or
    // revealed, a revealed library top, a face-down exiled card it may look at) and a
    // face-down permanent it controls (given to it, or taken — a move like any other).
    expect(mcp.notGranted).toContain(
      'see another player’s hidden cards except those shown to its seat or that it controls',
    )
    // …and stays out of what the grant does. The username and display currency are read
    // (get_account) but never written: account settings stay out of the write level.
    for (const absent of ['email', 'password', 'api key', 'scan']) {
      expect(read.toLowerCase()).not.toContain(absent)
      expect(write.toLowerCase()).not.toContain(absent)
    }
    for (const setting of ['username', 'currency']) {
      expect(write.toLowerCase()).not.toContain(setting)
    }
    // Short enough for the consent card on a phone.
    expect(mcp.read.items.length).toBeLessThanOrEqual(7)
    expect(mcp.write.items.length).toBeLessThanOrEqual(6)
  })

  it('describes an API app by every power an API key has (AuthUser / WritableUser)', () => {
    const api = accessDescriptions('api')
    const read = levelText(api.read)
    // GET /api/auth/me returns the email; collection, wish list, sealed, decks, life counter,
    // leagues.
    for (const covered of [
      'email address',
      'username and display settings',
      'collection, wish list and sealed products',
      'sharing settings',
      'decks and deck folders',
      'binders',
      // GET …/reservations/buy-list: a binder's gaps to buy.
      'binders, with a buy list of their gaps',
      'life-counter games',
      'leagues',
      'search the card catalog',
    ]) {
      expect(read).toContain(covered)
    }
    const write = levelText(api.write)
    for (const covered of [
      'cards and sealed products in your collection and wish list',
      'replace it entirely',
      'Create, edit, copy and delete decks',
      // The snapshot routes: take, restore (overwrites the deck's cards), delete.
      'save, restore and delete saved versions of a deck',
      'restoring one replaces the deck’s cards',
      'Change your username and display settings',
      'Make your collection, wish list, decks or binders public',
      // The binder routes: create/edit/delete/fill (an import included), and a linked
      // placement's or import's collection add.
      'create, fill, edit and delete binders',
      'adding cards to your collection when placing or importing them in a binder',
      // POST …/reservations/wishlist: a binder route that writes the wish list.
      'a binder’s reserved gaps to your wish list',
      'life-counter games',
      'create, edit and delete leagues',
    ]) {
      expect(write).toContain(covered)
    }
    // Short enough for the consent card on a phone.
    expect(api.read.items.length).toBeLessThanOrEqual(5)
    expect(api.write.items.length).toBeLessThanOrEqual(6)
    // The API grant's lists already cover account settings: no "not granted" line.
    expect(api.notGranted).toBeUndefined()
  })

  it('words the printer powers only on a deployment with printers on', () => {
    for (const kind of ['mcp', 'api'] as const) {
      const off = accessDescriptions(kind)
      expect(levelText(off.write).toLowerCase()).not.toContain('printer')
      const on = accessDescriptions(kind, { printers: true })
      expect(levelText(on.read)).toContain('thermal printers')
      expect(levelText(on.write)).toContain('Print cards')
      expect(levelText(on.write)).toContain('pair or unpair')
      expect(on.write.items.length).toBe(off.write.items.length + 1)
      expect(on.write.items.length).toBeLessThanOrEqual(7)
      // The base wording is untouched.
      expect(on.read.items.slice(0, -1)).toEqual(off.read.items)
    }
    expect(levelText(accessDescriptions('mcp', { printers: true }).write)).toContain(
      'paper comes out',
    )
  })

  it('words every kind of print, the job list and cancelling, for either grant', () => {
    for (const kind of ['mcp', 'api'] as const) {
      const { read, write } = accessDescriptions(kind, { printers: true })
      // list_print_jobs / GET …/jobs
      expect(levelText(read)).toMatch(/print (jobs|queues)/)
      // print_slip, print_test_page, cancel_print_job (and their REST twins)
      expect(levelText(write)).toContain('tabletop helpers')
      expect(levelText(write)).toContain('tokens')
      expect(levelText(write)).toContain('test pages')
      expect(levelText(write)).toContain('cancel waiting prints')
      // Printing and cancelling are writes: a read-only grant never claims them.
      expect(levelText(read)).not.toMatch(/cancel|test page|Print cards/)
    }
  })
})
