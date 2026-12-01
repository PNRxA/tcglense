import { request } from './client'
import type {
  OAuthAuthorizeParams,
  OAuthAuthorizePreview,
  OAuthAuthorizeRequest,
  OAuthAuthorizeResponse,
  OAuthGrantList,
} from './generated'

// ---------- OAuth authorization server (remote MCP clients) ----------
//
// The SPA side of the OAuth 2.1 server hosted MCP clients (Claude, ChatGPT, …) sign in
// through. Every call here is session-only on the server (`SessionUser`) and goes through
// the `useAuthed*` composables. The whole surface is behind `MCP_ENABLED`: with it off,
// each endpoint answers 404 — callers treat that as "this site doesn't offer it".
//
// The consent page relays the authorization request's raw query parameters verbatim; the
// server validates them (and builds every redirect URL) — the client never normalises a
// parameter or composes a redirect itself.

/** Validate an authorization request and describe what the consent screen should show. */
export function previewOAuthAuthorize(
  token: string,
  params: OAuthAuthorizeParams,
): Promise<OAuthAuthorizePreview> {
  return request<OAuthAuthorizePreview>('/api/oauth/authorize/preview', {
    method: 'POST',
    token,
    body: params,
  })
}

/** Record the user's approve/deny decision; answers where to send the browser next. */
export function decideOAuthAuthorize(
  token: string,
  body: OAuthAuthorizeRequest,
): Promise<OAuthAuthorizeResponse> {
  return request<OAuthAuthorizeResponse>('/api/oauth/authorize', {
    method: 'POST',
    token,
    body,
  })
}

/** The apps the signed-in user has approved (metadata only — never a token). */
export function listOAuthGrants(token: string): Promise<OAuthGrantList> {
  return request<OAuthGrantList>('/api/auth/oauth-grants', { token })
}

/** Revoke one approved app by grant id; it loses access immediately (`404` if unknown). */
export function revokeOAuthGrant(token: string, id: number): Promise<void> {
  return request<void>(`/api/auth/oauth-grants/${id}`, { method: 'DELETE', token })
}
