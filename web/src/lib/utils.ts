import type { ClassValue } from 'clsx'
import { clsx } from 'clsx'
import { twMerge } from 'tailwind-merge'

export function cn(...inputs: ClassValue[]) {
  return twMerge(clsx(inputs))
}

/**
 * The longest path `safeInternalPath` accepts. A sanity bound only — the open-redirect
 * defence is the shape rules below (leading `/`, no `//`, no backslash, no control
 * characters), which hold at any length. Sized for the OAuth consent round-trip
 * (`/oauth/authorize?…`): an app's registered redirect URI alone may be 2000 bytes before
 * percent-encoding, plus its `state`, PKCE challenge, client id and resource. The server
 * carries a sign-up's return path into the emailed completion link under the same bound
 * (`MAX_INTERNAL_REDIRECT_LEN` in `api/src/handlers/auth.rs`) — keep the two equal.
 */
export const MAX_INTERNAL_PATH_LENGTH = 8_192

/**
 * Return `target` only if it is a safe same-origin path, else null. Guards the
 * post-login `?redirect=` query against open redirects (protocol-relative `//host`
 * or backslash tricks `/\host`).
 */
export function safeInternalPath(target: unknown): string | null {
  if (
    typeof target !== 'string' ||
    target.length > MAX_INTERNAL_PATH_LENGTH ||
    !target.startsWith('/')
  ) {
    return null
  }
  if (target.startsWith('//') || target.includes('\\')) return null
  for (const char of target) {
    const codepoint = char.codePointAt(0) ?? 0
    if (codepoint <= 0x1f || (codepoint >= 0x7f && codepoint <= 0x9f)) return null
  }
  return target
}

/** Query flag the login page reads to say a too-long return path could not be kept. */
export const REDIRECT_DROPPED_QUERY = 'redirect_dropped'

/**
 * The login route's query for a signed-out visit to an auth-gated `fullPath`: carry it as
 * `?redirect=` when `safeInternalPath` will accept it back after sign-in, else say
 * explicitly that it was dropped (the login page then tells the user to start over),
 * rather than silently landing them on `/` mid-flow — e.g. an OAuth consent link whose
 * app sent an enormous `state`.
 */
export function loginRedirectQuery(fullPath: string): Record<string, string> {
  return safeInternalPath(fullPath) === null
    ? { [REDIRECT_DROPPED_QUERY]: '1' }
    : { redirect: fullPath }
}

/**
 * Return `raw` only if it is an `http://` **loopback** URL (127.0.0.1 / localhost /
 * [::1]), else null. Gates the CLI sign-in redirect (`/cli-login`): the one-time
 * authorization code is only ever handed to a local loopback listener, never an
 * off-origin URL, so a crafted `?redirect_uri=` can't exfiltrate it. `URL.hostname`
 * normalizes the tricky forms (`user@evil`, `127.0.0.1.evil.com`, uppercase, IDN)
 * to a host the exact allow-list rejects.
 */
export function loopbackRedirectUri(raw: unknown): string | null {
  if (typeof raw !== 'string' || !raw) return null
  try {
    const url = new URL(raw)
    // `new URL('http://[::1]:x').hostname` is the bracketed `[::1]`.
    const host = url.hostname
    if (
      url.protocol === 'http:' &&
      (host === '127.0.0.1' || host === 'localhost' || host === '[::1]')
    ) {
      return raw
    }
  } catch {
    // Not a parseable URL — treated as invalid.
  }
  return null
}

/** A reverse-DNS private-use scheme (it has a dot, so never `javascript:` and the like), or https. */
const APP_CALLBACK_SHAPE = /^(?:https:\/\/|[a-z][a-z0-9-]*(?:\.[a-z0-9-]+)+:\/)/

/**
 * Return `raw` only if it is, character for character, one of the packaged app's sign-in
 * callbacks the server lists (`app_auth_redirect_uris` in `/api/config`), else null. The app's
 * counterpart of `loopbackRedirectUri` on `/cli-login`. The list is the rule and the server
 * checks it again; the shape is a second lock, since the result goes to `window.location`.
 */
export function appCallbackRedirectUri(raw: unknown, allowed: readonly string[]): string | null {
  if (typeof raw !== 'string' || !allowed.includes(raw)) return null
  return APP_CALLBACK_SHAPE.test(raw) ? raw : null
}
