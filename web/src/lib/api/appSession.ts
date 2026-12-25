import { request } from './client'
import type { AppSessionResponse } from './generated'

// The packaged app's session calls: the refresh token travels in JSON bodies, because the app
// keeps it in the platform's secure storage and can't send the website's cookie cross-origin.
// Nothing on the website uses these. They need `APP_AUTH_REDIRECT_URIS` set on the server.
//
// `credentials: 'omit'` is required, not tidiness: the app's origin is never allowed
// credentials, so the browser would discard the answer to any other request.

const TIMEOUT_MS = 15_000

export type { AppSessionResponse } from './generated'

function post<T>(path: string, body: Record<string, string>): Promise<T> {
  return request<T>(path, { method: 'POST', body, credentials: 'omit', timeoutMs: TIMEOUT_MS })
}

/** Spend the one-time code from the sign-in callback. `redirectUri` must be the one the sign-in
 * was started with, or the code is lost. */
export function exchangeAppCode(args: {
  code: string
  codeVerifier: string
  redirectUri: string
}): Promise<AppSessionResponse> {
  return post<AppSessionResponse>('/api/auth/cli/token', {
    code: args.code,
    code_verifier: args.codeVerifier,
    redirect_uri: args.redirectUri,
  })
}

/** The `ApiError.code` of a refused refresh (always a 401). Branch on these, never on the
 * message: they are a wire contract for installed apps (`RefreshRefusal` in the API). */
export const REFRESH_REFUSED = {
  /** The request carried no token (or the server has the app sign-in turned off). */
  missing: 'refresh_missing',
  /** Unknown, expired, revoked or reused: sign in again. */
  invalid: 'refresh_invalid',
  /** Already rotated, and its successor hasn't been used. */
  superseded: 'refresh_superseded',
} as const

/** Rotate the refresh token. The one passed in is spent: store the returned one before doing
 * anything else, and never run two of these at once. */
export function refreshAppSession(refreshToken: string): Promise<AppSessionResponse> {
  return post<AppSessionResponse>('/api/auth/refresh', { refresh_token: refreshToken })
}

/** Revoke the session. Always resolves unless the request itself fails. */
export function logoutAppSession(refreshToken: string): Promise<void> {
  return post<void>('/api/auth/logout', { refresh_token: refreshToken })
}
