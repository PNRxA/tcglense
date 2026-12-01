import type { LocationQuery } from 'vue-router'
import type { OAuthAuthorizeParams } from '@/lib/api/generated'

// Pure halves of the OAuth consent page (`/oauth/authorize`, views/OAuthAuthorizeView.vue)
// and the connected-apps list. Unit-tested without mounting.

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

/** Plain-language description of each access level, shared by consent and the list. */
export const OAUTH_ACCESS_DESCRIPTIONS = {
  read: 'View your collection and wish list, and search the card catalog.',
  write: 'Add and remove cards in your collection and wish list.',
} as const

/** A granted scope string (`"read"` / `"read write"`) as a short label. */
export function grantAccessLabel(scope: string): string {
  return scope.split(' ').includes('write') ? 'Read and modify' : 'Read-only'
}
