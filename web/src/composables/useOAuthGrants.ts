import { useQueryClient } from '@tanstack/vue-query'
import { listOAuthGrants, revokeOAuthGrant } from '@/lib/api'
import type { OAuthGrantList } from '@/lib/api/generated'
import { useAuthedMutation, useAuthedQuery } from '@/lib/queries'

// Server state for the API & apps page's "Connected apps" card: the OAuth grants the user approved
// (assistants over MCP and apps on the REST API, e.g. `tcglense login`). Session-only on the
// server; both endpoints 404 when the site has OAuth off (`OAUTH_ENABLED`, which
// `MCP_ENABLED` implies), which the card reads as "render nothing" — GET /api/config's
// `oauth_enabled` only lets it show a loading line before the list answers. MCP_ENABLED
// alone controls only the card's MCP URL block (`mcp_enabled` / `mcp_url` on the config).

const OAUTH_GRANTS_QUERY_KEY = ['oauth-grants'] as const

/** The signed-in user's approved apps (metadata only). */
export function useOAuthGrantsQuery() {
  // Bound first, as the neighbours do: vue-query's deep option types reject the key in
  // an inline literal through `useAuthedQuery`'s Omit<> signature.
  const options = {
    queryKey: OAUTH_GRANTS_QUERY_KEY,
    queryFn: (token: string) => listOAuthGrants(token),
    // Grants change when the user approves an app (another page) or revokes one here
    // (invalidated below) — the API-key list's window.
    staleTime: 60_000,
  }
  return useAuthedQuery<OAuthGrantList>(options)
}

/** Revoke an app's grant by id; invalidates the list. */
export function useRevokeOAuthGrantMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, id: number) => revokeOAuthGrant(token, id),
    onSettled: () => qc.invalidateQueries({ queryKey: OAUTH_GRANTS_QUERY_KEY }),
  }
  return useAuthedMutation<void, number>(options)
}
