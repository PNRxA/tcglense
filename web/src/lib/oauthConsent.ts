import type { LocationQuery } from 'vue-router'
import type { OAuthAuthorizeParams, OAuthResourceKind } from '@/lib/api/generated'

// Pure halves of the OAuth consent page (`/oauth/authorize`, views/OAuthAuthorizeView.vue)
// and the connected-apps list. Unit-tested without mounting.

/**
 * The profile's "Connected apps" card's anchor id. The card scrolls itself into view when
 * the route carries this hash — its content lands only once its list query answers, after
 * the router's own hash scroll has already run (see `ConnectedAppsManager.vue`).
 */
export const CONNECTED_APPS_ID = 'connected-apps'
/** The deep link to that card (the homepage's AI-assistants row). */
export const CONNECTED_APPS_PATH = `/profile#${CONNECTED_APPS_ID}`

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

/** What each access level means, in plain language. */
export type OAuthAccessDescriptions = {
  readonly read: OAuthAccessLevel
  readonly write: OAuthAccessLevel
}

/**
 * Plain-language description of each access level, per resource kind. **This is the user's
 * informed consent, so it must cover everything the grant can do** (docs/invariants.md §
 * OAuth authorization server):
 *
 * - `mcp`: the MCP server's forty-three tools. Read: `search_cards` / `list_printings` /
 *   `search_art_tags` / `search_keywords` / `list_releases` (the public catalog, incl. art
 *   tags, the keyword glossary and the release calendar), `search_precons` / `get_precon`
 *   (preconstructed decklists), `search_products` / `get_product` (sealed products),
 *   `get_holdings` / `get_product_holdings` / `list_product_holdings` (card and
 *   sealed-product counts in the collection and wish list, and each list's sealed products
 *   with their value summary), `list_decks` / `get_deck` (the user's decks, with legality),
 *   `list_deck_folders`, `get_deck_analysis` (stats, mana base, roles, bracket, tokens,
 *   combos, pricing, suggestions — which read the collection — and a goldfish simulation),
 *   `list_life_games` / `get_life_game` (life-counter games with their seats, life totals,
 *   counters, history, results and linked deck / commander names) and `get_deck_records`
 *   (each deck's win/loss record). Write: `add_cards` / `remove_cards` / `add_products` /
 *   `remove_products` (card and sealed-product counts in the collection or wish list, as
 *   deltas), `add_deck_to_collection` (every card of one of the user's decks or of a
 *   published precon into the collection), `create_deck` (incl. from a precon) /
 *   `update_deck` / `delete_deck` / `add_deck_cards` / `remove_deck_cards` /
 *   `move_deck_cards` / `change_deck_card_printings` (the user's decks and their cards, incl.
 *   a printing swap), `create_deck_section` / `update_deck_section` / `delete_deck_section` /
 *   `reorder_deck_sections` (their sections), `create_deck_folder` / `rename_deck_folder` /
 *   `delete_deck_folder` / `move_deck_to_folder` (deck folders and moving decks between
 *   them), and `start_life_game` (may link a seat to one of the user's decks by its
 *   `deck_id` from `list_decks`) / `change_life` / `undo_life_change` / `finish_life_game`
 *   (the result feeds the per-deck record). Nothing else — no publishing, imports, exports,
 *   account settings or deleting life-counter games.
 * - `api`: an API-audience token has API-key semantics wholesale — every `AuthUser` route
 *   (read) and, with write, every `WritableUser` route in `api/src/router.rs`. The lists
 *   below group those routes: account (`/api/auth/me` returns the email; username,
 *   currency and accent), collection / wish list / sealed products (incl. analytics, exports,
 *   imports — replace mode included — and the visibility toggles that make them public),
 *   decks, folders and deck analysis (incl. copying precons and public decks, adding a deck
 *   to the collection, deck visibility), the life counter, and catalog search / photo scan.
 *   A new delegated-credential route means revisiting these lists.
 */
export const OAUTH_ACCESS_DESCRIPTIONS = {
  mcp: {
    read: {
      lead:
        'View your collection and wish list (cards and sealed products), your decks, deck ' +
        'folders, deck analysis, life-counter games and deck win/loss records, and search ' +
        'the card catalog, preconstructed decks and sealed products.',
      items: [],
    },
    write: {
      lead:
        'Add and remove cards and sealed products in your collection and wish list, add ' +
        'every card of one of your decks or a preconstructed deck to your collection, ' +
        'create, edit and delete your decks and deck folders, move decks between folders, ' +
        'and start, update and finish life-counter games.',
      items: [],
    },
  },
  api: {
    read: {
      lead: 'View everything in your account and search the card catalog:',
      items: [
        'Your email address, username and display settings',
        'Your collection, wish list and sealed products, with value history and sharing settings',
        'Your decks and deck folders, with their analysis',
        'Your life-counter games',
      ],
    },
    write: {
      lead: 'Make changes to your account, including:',
      items: [
        'Add, change and remove cards and sealed products in your collection and wish list',
        'Import into your collection, or replace it entirely',
        'Create, edit, copy and delete decks and deck folders',
        'Change your username and display settings',
        'Make your collection, wish list or decks public',
        'Record and delete life-counter games',
      ],
    },
  },
} as const satisfies Record<OAuthResourceKind, OAuthAccessDescriptions>

/** The access-level wording for a grant of this resource kind. */
export function accessDescriptions(kind: OAuthResourceKind): OAuthAccessDescriptions {
  return OAUTH_ACCESS_DESCRIPTIONS[kind]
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
