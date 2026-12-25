import { deleteAccount } from '@/lib/api'
import { useAuthedMutation } from '@/lib/queries'
import { useAuthStore } from '@/stores/auth'

/** Delete the signed-in account for good. Success ends the local session exactly as signing
 * out does — the identity change is also what drops every cached per-user query
 * (`useAuthCacheReset`). A wrong password is a 403, so it never triggers a token refresh. */
export function useDeleteAccountMutation() {
  const auth = useAuthStore()
  const options = {
    mutationFn: (token: string, vars: { password: string }) => deleteAccount(token, vars.password),
    onSuccess: () => auth.logout(),
    // Offline, fail at once. By default the mutation would wait for the connection and then
    // delete the account by itself, perhaps long after whoever asked had thought better of it.
    networkMode: 'always' as const,
    // The variables hold the typed password: don't keep them in the mutation cache.
    gcTime: 0,
  }
  return useAuthedMutation<void, { password: string }>(options)
}
