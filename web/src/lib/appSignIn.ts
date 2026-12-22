// The packaged app's half of the browser sign-in (`/cli-login`), as pure functions: what to
// remember, which page to open in the system browser, and what its callback means. The website
// itself uses none of this; the calls that follow are in `lib/api/appSession.ts`.

export interface AppSignIn {
  /** The page to open in the system browser (never an embedded webview). */
  url: string
  /** Kept by the app until the callback; none of these leave it except as described there. */
  state: string
  codeVerifier: string
  redirectUri: string
}

export type AppCallback =
  | { kind: 'code'; code: string }
  | { kind: 'denied' }
  /** Not the answer to this sign-in: ignore it and keep waiting. */
  | { kind: 'unrelated' }

function toHex(bytes: Uint8Array): string {
  return Array.from(bytes, (b) => b.toString(16).padStart(2, '0')).join('')
}

function randomHex(): string {
  return toHex(crypto.getRandomValues(new Uint8Array(32)))
}

/** The PKCE challenge the server expects: SHA-256 of the verifier in lowercase **hex** (not the
 * base64url of RFC 7636). */
export async function codeChallenge(verifier: string): Promise<string> {
  const digest = await crypto.subtle.digest('SHA-256', new TextEncoder().encode(verifier))
  return toHex(new Uint8Array(digest))
}

/** Start a sign-in at `siteOrigin` (the site the app is built for, e.g. `https://example.com`). */
export async function createAppSignIn(siteOrigin: string, redirectUri: string): Promise<AppSignIn> {
  const state = randomHex()
  const codeVerifier = randomHex()
  const url = new URL('/cli-login', siteOrigin)
  url.searchParams.set('redirect_uri', redirectUri)
  url.searchParams.set('state', state)
  url.searchParams.set('code_challenge', await codeChallenge(codeVerifier))
  return { url: url.toString(), state, codeVerifier, redirectUri }
}

/**
 * Read the URL the app was opened with. Any app or page can open that URL, so anything without
 * this sign-in's own `state` is unrelated — including a code somebody else wants us to use.
 */
export function readAppCallback(
  url: string,
  signIn: Pick<AppSignIn, 'state' | 'redirectUri'>,
): AppCallback {
  const query = url.indexOf('?')
  if (query === -1 || url.slice(0, query) !== signIn.redirectUri) return { kind: 'unrelated' }
  const params = new URLSearchParams(url.slice(query + 1).split('#')[0])
  if (!signIn.state || params.get('state') !== signIn.state) return { kind: 'unrelated' }
  const code = params.get('code')
  return code ? { kind: 'code', code } : { kind: 'denied' }
}
