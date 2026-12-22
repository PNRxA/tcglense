import { computed, toValue, type MaybeRefOrGetter } from 'vue'
import {
  useMutation,
  useQuery,
  type NetworkMode,
  type UseMutationOptions,
  type UseQueryOptions,
} from '@tanstack/vue-query'
import type { ApiError } from '@/lib/api'
import { useAuthStore } from '@/stores/auth'

/**
 * `useQuery` for authenticated endpoints — the canonical way to read server state.
 *
 * The `queryFn` is handed a valid access token; the auth store's `authFetch`
 * transparently restores/refreshes it and retries once on a 401, so individual
 * queries never deal with token expiry. Failures surface as {@link ApiError}, and
 * the global retry policy (see `queryClient.ts`) skips 4xx.
 *
 * Reactivity reminder: put reactive params *inside* `queryKey` as refs/computed
 * (e.g. `['prices', productId, range]`), never `productId.value` — otherwise the
 * value is baked in and refetch-on-change silently breaks.
 *
 * The signed-out gate is baked in: the query is always disabled while signed out (its
 * `queryFn` needs an access token, so it can never usefully run then), ANDed with the
 * caller's optional `enabled`. `enabled` is narrowed to `MaybeRefOrGetter<boolean>`
 * (mirroring the `queryFn` redeclaration): query-core also accepts a `(query) => boolean`
 * form, which `toValue` would miscall as a 0-arg getter, so we reject it here.
 *
 * ```ts
 * const { data, isPending, error } = useAuthedQuery({
 *   queryKey: ['prices', productId, range],
 *   queryFn: (token) => api.priceHistory(token, productId.value, range.value),
 * })
 * ```
 */
export function useAuthedQuery<TData>(
  options: Omit<UseQueryOptions<TData, ApiError, TData>, 'queryFn' | 'enabled'> & {
    queryFn: (token: string) => Promise<TData>
    enabled?: MaybeRefOrGetter<boolean>
  },
) {
  const auth = useAuthStore()
  const { queryFn, enabled } = options
  // The merged object is a valid UseQueryOptions at runtime, but vue-query's deeply
  // reactive option types defeat TS inference through the spread (it can't see the
  // required queryKey), so bridge via `unknown`. Caller-facing typing on `options`
  // (incl. the required queryKey) is unaffected.
  return useQuery<TData, ApiError, TData>({
    ...options,
    queryFn: () => auth.authFetch(queryFn),
    enabled: computed(() => auth.isAuthenticated && toValue(enabled ?? true)),
    // Tag every authenticated (per-user) query so the cache can be wiped wholesale
    // when the signed-in identity changes — see `useAuthCacheReset`. Without this the
    // previous account's collection/wish list lingers in the cache and shows through
    // to the next user until a hard refresh (issue #177).
    meta: { authed: true },
  } as unknown as UseQueryOptions<TData, ApiError, TData>)
}

/**
 * `useMutation` for authenticated writes (e.g. collection edits). The `mutationFn`
 * is handed a valid access token plus the call's variables. Pair with
 * `queryClient.invalidateQueries` in `onSettled` to refresh dependent views
 * (collection list, set-completion %, valuation) after a write.
 *
 * ```ts
 * const qc = useQueryClient()
 * const toggle = useAuthedMutation({
 *   mutationFn: (token, vars: ToggleVars) => api.toggleOwned(token, vars),
 *   onSettled: () => qc.invalidateQueries({ queryKey: ['collection'] }),
 * })
 * ```
 */
export function useAuthedMutation<TData, TVariables = void>(
  options: Omit<UseMutationOptions<TData, ApiError, TVariables>, 'mutationFn'> & {
    mutationFn: (token: string, variables: TVariables) => Promise<TData>
    networkMode?: NetworkMode
  },
) {
  const auth = useAuthStore()
  const { mutationFn } = options
  return useMutation<TData, ApiError, TVariables>({
    ...options,
    mutationFn: (variables) => auth.authFetch((token) => mutationFn(token, variables)),
  } as UseMutationOptions<TData, ApiError, TVariables>)
}
