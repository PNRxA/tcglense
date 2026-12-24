import type { LocationQuery } from 'vue-router'
import type { OAuthAuthorizeParams, OAuthResourceKind } from '@/lib/api/generated'

// Pure halves of the OAuth consent page (`/oauth/authorize`, views/OAuthAuthorizeView.vue)
// and the connected-apps list. Unit-tested without mounting.

/**
 * The "Connected apps" card's anchor id (on the API & apps page, `/integrations`). The card
 * scrolls itself into view when the route carries this hash — its content lands only once
 * its list query answers, after the router's own hash scroll has already run (see
 * `ConnectedAppsManager.vue`).
 */
export const CONNECTED_APPS_ID = 'connected-apps'
/**
 * The deep link to that card (the homepage's AI-assistants row, the consent page). The old
 * `/profile#connected-apps` link redirects here (the router's `redirectLegacyConnectedApps` guard).
 */
export const CONNECTED_APPS_PATH = `/integrations#${CONNECTED_APPS_ID}`

/** The authorization-request parameters the consent page relays to the server, verbatim. */
export const OAUTH_AUTHORIZE_PARAM_KEYS = [
  'client_id',
  'redirect_uri',
  'response_type',
  'scope',
  'state',
  'code_challenge',
  'code_challenge_method',
  'resource',
] as const satisfies readonly (keyof OAuthAuthorizeParams)[]

/**
 * Lift the eight authorization parameters out of the route query, exactly as given: a
 * repeated parameter contributes its first value, a value-less one (`?scope`) is absent,
 * an empty one (`?scope=`) stays `''`. Nothing is trimmed, defaulted or normalised — the
 * server's validation decides what every value means.
 */
export function authorizeParamsFromQuery(query: LocationQuery): OAuthAuthorizeParams {
  const params: OAuthAuthorizeParams = {}
  for (const key of OAUTH_AUTHORIZE_PARAM_KEYS) {
    const raw = query[key]
    const value = Array.isArray(raw) ? raw[0] : raw
    if (typeof value === 'string') params[key] = value
  }
  return params
}

/**
 * The one gate in front of every browser navigation the consent page makes: returns the
 * URL to go to only when `raw` parses as an absolute `https:` or `http:` URL, else null.
 * Rejects `javascript:` / `data:` / any other scheme, relative and protocol-relative
 * references, and malformed input. The server built the URL (from a redirect URI it
 * validated at registration); this check is defence in depth, never a builder — the
 * returned string is the parser's own serialisation of exactly what was checked.
 */
export function safeClientRedirect(raw: unknown): string | null {
  if (typeof raw !== 'string' || raw.length === 0) return null
  let url: URL
  try {
    // No base: a relative or protocol-relative reference throws instead of resolving.
    url = new URL(raw)
  } catch {
    return null
  }
  if (url.protocol !== 'https:' && url.protocol !== 'http:') return null
  return url.href
}

/** Whether the requested scope set asks for write access. */
export function requestsWrite(scopes: readonly string[]): boolean {
  return scopes.includes('write')
}

/** What the user grants: the full `read write` request, or a downgrade to `read`. */
export type OAuthAccessChoice = 'read write' | 'read'

/**
 * One access level in plain language: a short lead sentence, and — when the level reaches
 * more than one line can honestly say — a compact list of what it covers.
 */
export type OAuthAccessLevel = { readonly lead: string; readonly items: readonly string[] }

/**
 * What each access level means, in plain language, plus — where a user could reasonably
 * expect more — one sentence naming what the grant can never do, at either level.
 */
export type OAuthAccessDescriptions = {
  readonly read: OAuthAccessLevel
  readonly write: OAuthAccessLevel
  readonly notGranted?: string
}

/**
 * Plain-language description of each access level, per resource kind. **This is the user's
 * informed consent, so it must cover everything the grant can do** (docs/invariants.md §
 * OAuth authorization server):
 *
 * - `mcp`: the MCP server's one hundred and five tools (`api/src/mcp/server.rs` `tool_list()`),
 *   of which `is_write_tool` flags fifty-seven — plus, on a deployment with printers on, the six
 *   printer tools (`list_printers` and `list_print_jobs`; `print_card`, `print_slip` — a tabletop
 *   helper or a custom token — `print_test_page` and `cancel_print_job`, the writes), worded by
 *   {@link PRINTER_ACCESS} (one hundred and eleven, sixty-one writes). Read, by item:
 *   1. collection and wish list — `get_holdings` / `list_holdings` (counts, and paging the
 *      cards on either list), `get_holdings_analysis` (summary, per-set completion,
 *      breakdown; the collection's value history, value change and movers),
 *      `get_product_holdings` / `list_product_holdings` (sealed copies, value summary),
 *      `get_buildable_precons` (precons ranked by how much of each the collection holds;
 *      one precon's missing cards are `get_needed_cards` / `get_buy_list` with `precon`),
 *      and binders — `list_binders` / `get_binder` (pages, reserved gaps),
 *      `find_binders_with_card`, `get_buy_list` with a binder (its gaps to buy);
 *   2. exports and imports — `export_holdings` / `export_deck` (text / CSV),
 *      `get_import_job`;
 *   3. decks — `list_decks` / `get_deck` (with legality), `list_deck_folders`,
 *      `get_deck_analysis` (stats, group odds, legality, mana, roles, bracket, tokens, combos,
 *      pricing, suggestions — which read the collection — goldfish; also on a precon or another
 *      player's public deck), `compare_decks` (either side optionally as of a snapshot),
 *      `list_deck_snapshots`, `get_needed_cards`, `get_buy_list` (from the needed cards, a
 *      precon's missing cards or the wish list, with a TCGplayer link), `find_decks_with_card`,
 *      `get_shared_cards` (owned cards several decks run in more copies than are held);
 *   4. life counter, leagues and play table — `list_life_games` / `get_life_game`,
 *      `get_deck_records`, `list_leagues` / `get_league` (roster, standings, rounds and tables,
 *      per-deck records),
 *      `get_play_table` (a table the user seated their assistant at, as the assistant's own
 *      seat sees it — that seat's own hand and sideboard, and its own library only when it
 *      looks (`look_top` / `search_library`, answered to it alone); of the other seats' hidden
 *      cards none (no other hand, no other library) but one shown to that seat (a hand card
 *      revealed or shown to it, a revealed library top, a face-down exiled card it may look
 *      at) or a face-down permanent it controls; and while it sits there, the deck seal
 *      withholds every deck loaded at another seat from every tool until the game ends);
 *   5. account, sharing and alerts — `get_account` (the username, handle and display
 *      currency — never the email), `get_sharing` (what is public, the handle and profile
 *      link), `list_price_alerts` (the alerts, and only *whether* a delivery channel is on —
 *      never its webhook, token, chat id or address);
 *   6. other players — `get_public_profile`, and the `handle` argument of `get_holdings` (one
 *      list per call), `list_holdings`, `get_holdings_analysis`, `list_product_holdings`,
 *      `list_decks`, `get_deck` and `get_deck_analysis` (only what that player made public);
 *   7. the public catalog — `search_cards` / `list_printings` / `get_card` (rules text,
 *      legality, prices, rulings, price history, combos, containing products / precons, art
 *      and function (oracle) tags) / `search_art_tags` / `search_oracle_tags` /
 *      `search_keywords` / `search_rules` (the Comprehensive Rules text), `list_sets` /
 *      `get_set`,
 *      `search_products` / `get_product` / `get_product_analysis` (price history, expected
 *      value, a simulated opening, containing products), `search_precons` / `get_precon`,
 *      `list_releases`, `get_catalog_info` (formats, product / precon types, data freshness).
 *   Write, by item:
 *   1. `add_cards` / `remove_cards` / `add_products` / `remove_products` (deltas, either
 *      list), `change_card_printings` (held copies to another printing, either list),
 *      `add_deck_to_collection` (one of the user's decks, a precon, or another player's
 *      public deck by handle), `add_binder_gaps_to_wish_list` (a binder's gaps to buy onto
 *      the wish list) and `fill_binder_gaps` (a linked binder's reserved gaps filled from the
 *      collection's free copies — moves copies into the binder, adds nothing to the
 *      collection; the only binder write — no tool creates, edits or deletes a binder);
 *   2. `import_collection` (merge, overwrite, or **replace** — deletes every owned card the
 *      import does not hold);
 *   3. `create_deck` (incl. from a precon, or from a simulated sealed opening — a pool of
 *      cards the user doesn't own, written to a new deck only) / `import_deck` / `copy_deck` (own, or another
 *      player's public deck) / `update_deck` / `delete_deck` / `add_deck_cards` /
 *      `remove_deck_cards` / `move_deck_cards` / `change_deck_card_printings`, the section
 *      tools `create_` / `update_` / `delete_` / `reorder_deck_sections`, the snapshot tools
 *      `snapshot_deck` / `restore_deck_snapshot` (**overwrites** the deck's sections and
 *      cards with an earlier version) / `delete_deck_snapshot`, and the folder tools
 *      `create_` / `rename_` / `delete_deck_folder` / `move_deck_to_folder`;
 *   4. `set_sharing` (publishing: the collection, wish list or a deck public or private);
 *   5. `start_life_game` / `change_life` / `undo_life_change` / `finish_life_game` (the
 *      result feeds the deck records), `update_life_game` / `delete_life_game` (deleting
 *      also drops a finished game from those records), `add_` / `update_` / `remove_` /
 *      `reorder_life_players`; leagues — `create_` / `update_` (incl. finishing and reopening) /
 *      `delete_league` (its games are kept), `add_` / `update_` / `remove_league_player` (a
 *      default deck or commander, dropping), `pair_league_round` (the server draws it),
 *      `add_league_match` (by hand, or attaching a tracked game — which links its seats to the
 *      roster, a finished game's too), `delete_league_match` and `start_league_match` (records a
 *      new life-counter game); and the play table — `join_play_room` (an assistant seat of
 *      its own at a table the user hosts or sits at, never the user's seat) / `load_play_deck`
 *      (one of the user's decks or a precon) / `play_action` (moves at that seat only) /
 *      `leave_play_room`;
 *   6. `create_price_alert` / `update_price_alert` / `delete_price_alert`.
 *   `notGranted` names the rest: no tool reads the email or changes account settings (the
 *   username and display currency are read, never written), and none touches API keys,
 *   connected apps, alert delivery channels, the user's own play seat (or another seat's hidden
 *   cards, except those shown to the assistant's seat or that it controls) or photo scanning.
 *   The grant also serves the server's prompts (`api/src/mcp/prompts/` — static text that
 *   reads nothing) and the user's decks as resources (`api/src/mcp/resources.rs` — the same
 *   read as `get_deck` / `list_decks`), so neither needs wording of its own.
 *   A new tool means revisiting these lists (and their spec).
 * - `api`: an API-audience token has API-key semantics wholesale — every `AuthUser` route
 *   (read) and, with write, every `WritableUser` route in `api/src/router.rs`. The lists
 *   below group those routes: account (`/api/auth/me` returns the email; username,
 *   currency and accent), collection / wish list / sealed products (incl. analytics — the
 *   precon ranking and a precon's missing cards among them — exports,
 *   imports — replace mode included — and the visibility toggles that make them public),
 *   decks, folders and deck analysis (incl. copying precons and public decks, saving a
 *   simulated sealed opening as a deck, adding a deck to the collection, deck visibility,
 *   and deck snapshots — taking, restoring [overwriting a deck's cards], deleting), binders
 *   (create / edit / delete, placing and moving cards, importing a set or a sealed product —
 *   also on create — reserving and clearing slots or filling them from the collection's free
 *   copies (which adds nothing to it), binder visibility, placing or importing
 *   cards into a linked binder with `add_to_collection`, which adds them to the collection,
 *   the reserved gaps' shopping list (read), and adding those gaps to the wish list), the
 *   life counter and leagues (rosters, rounds, matches — starting a match records a
 *   life-counter game), and catalog search / photo scan. With printers on, the printer
 *   routes an API key reaches ({@link PRINTER_ACCESS}): the printer and job lists, a card's
 *   print preview, and the slip catalog and slip preview (read); printing a card, a tabletop
 *   helper slip or a custom token slip, a test print or a raw image, and cancelling a queued
 *   job (write) — never pairing, renaming or unpairing (session only).
 *   A new delegated-credential route means revisiting these lists.
 */
export const OAUTH_ACCESS_DESCRIPTIONS = {
  mcp: {
    read: {
      lead: 'View your cards, decks, binders, games and price alerts, and browse the catalog:',
      items: [
        'Your collection and wish list (cards and sealed products), with their value, set ' +
          'completion, value history and price movers, and how much of each preconstructed ' +
          'deck you already own; and your binders — their pages, the gaps left for cards and ' +
          'a buy list of those gaps',
        'Your decks and deck folders, with their analysis, comparisons, saved versions, the ' +
          'cards they still need or share between them, and buy lists',
        'Exports of your collection, wish list and decks, and the progress of your imports',
        'Your life-counter games, leagues and standings, and your decks’ win/loss records, and ' +
          'the online play tables you seat it at — at the table only what its own seat may ' +
          'see, and, while that game ' +
          'is on, none of your decks loaded at the other seats (a precon is public, and a ' +
          'table idle for 12 hours releases them)',
        'Your username and display currency, what you share publicly, and your price alerts',
        'Other players’ public profiles, collections, wish lists, sealed products and decks',
        'The card catalog: cards, prices, rulings, sets, sealed products, preconstructed ' +
          'decks and release dates',
      ],
    },
    write: {
      lead: 'Change your cards, decks, binders, games, sharing and price alerts:',
      items: [
        'Add, change and remove cards and sealed products in your collection and wish list, ' +
          'including every card of a deck or preconstructed deck and a binder’s gaps (added ' +
          'to your wish list), and fill a binder’s gaps with cards from your collection',
        'Import into your collection — or replace it, removing every card not in the import',
        'Create, import, copy, edit and delete decks and deck folders, including copies of ' +
          'other players’ public decks and decks saved from a simulated pack opening, and ' +
          'save, restore and delete saved versions of a deck — restoring one replaces the ' +
          'deck’s cards',
        'Make your collection, wish list or decks public — visible to anyone on the internet ' +
          '— or private again',
        'Record, edit and delete life-counter games and their players, create, run and delete ' +
          'leagues — their players, pairings and tables, starting a table’s game — and take a ' +
          'seat of its own at your online play tables to play against you',
        'Create, change and delete price alerts',
      ],
    },
    notGranted:
      'It can never see your email address, change your account settings or password, ' +
      'manage API keys or connected apps, see or change where your alerts are sent ' +
      '(Discord, Telegram, email), play your own seat at a play table or see another player’s ' +
      'hidden cards except those shown to its seat or that it controls, or use photo scanning.',
  },
  api: {
    read: {
      lead: 'View everything in your account and search the card catalog:',
      items: [
        'Your email address, username and display settings',
        'Your collection, wish list and sealed products, with value history and sharing settings',
        'Your decks and deck folders, with their analysis and saved versions, and your ' +
          'binders, with a buy list of their gaps',
        'Your life-counter games and leagues',
      ],
    },
    write: {
      lead: 'Make changes to your account, including:',
      items: [
        'Add, change and remove cards and sealed products in your collection and wish list — ' +
          'including adding cards to your collection when placing or importing them in a ' +
          'binder, and a binder’s reserved gaps to your wish list',
        'Import into your collection, or replace it entirely',
        'Create, edit, copy and delete decks and deck folders, and save, restore and delete ' +
          'saved versions of a deck — restoring one replaces the deck’s cards — and create, ' +
          'fill, edit and delete binders',
        'Change your username and display settings',
        'Make your collection, wish list, decks or binders public',
        'Record and delete life-counter games, and create, edit and delete leagues',
      ],
    },
  },
} as const satisfies Record<OAuthResourceKind, OAuthAccessDescriptions>

/**
 * The thermal-printer powers a grant gets — only on a deployment that runs printers
 * (`printers` on the consent preview itself, never the separately fetched `/api/config`),
 * so they are worded only there. Turning printers on
 * later extends existing grants, as every release that adds a delegated route or tool does.
 */
export const PRINTER_ACCESS = {
  mcp: {
    read: 'Your paired thermal printers, whether they are online, and their print jobs',
    write:
      'Print cards, tabletop helpers, custom tokens and test pages on your paired thermal ' +
      'printers — paper comes out — and cancel waiting prints; it can never pair or unpair a ' +
      'printer',
  },
  api: {
    read: 'Your paired thermal printers and their print queues',
    write:
      'Print cards, tabletop helpers, tokens, test pages and images on your paired thermal ' +
      'printers and cancel waiting prints — never pair or unpair a printer',
  },
} as const satisfies Record<OAuthResourceKind, { read: string; write: string }>

/** Deployment features that add powers to a grant (from the consent preview). */
export interface ConsentFeatures {
  printers?: boolean
}

/** The access-level wording for a grant of this resource kind on this deployment. */
export function accessDescriptions(
  kind: OAuthResourceKind,
  features: ConsentFeatures = {},
): OAuthAccessDescriptions {
  const base = OAUTH_ACCESS_DESCRIPTIONS[kind]
  if (!features.printers) return base
  const printers = PRINTER_ACCESS[kind]
  return {
    ...base,
    read: { ...base.read, items: [...base.read.items, printers.read] },
    write: { ...base.write, items: [...base.write.items, printers.write] },
  }
}

/** One line on the consent page saying how the app will connect. */
export function resourceKindConsentLine(kind: OAuthResourceKind): string {
  return kind === 'mcp'
    ? 'It will connect as an AI assistant (MCP).'
    : 'It will use the TCGLense API on your behalf.'
}

/** A grant's resource kind as a short label for the connected-apps list. */
export function resourceKindLabel(kind: OAuthResourceKind): string {
  return kind === 'mcp' ? 'Assistant (MCP)' : 'API app'
}

/** A granted scope string (`"read"` / `"read write"`) as a short label. */
export function grantAccessLabel(scope: string): string {
  return scope.split(' ').includes('write') ? 'Read and modify' : 'Read-only'
}
