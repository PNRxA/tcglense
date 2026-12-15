import { computed, toValue, type MaybeRefOrGetter } from 'vue'
import { useAuthStore } from '@/stores/auth'

/** Whether "Find trades" with `handle` is offered: hidden on your own profile or collection,
 * and until the session is known (so it never flashes there). A signed-out visitor is offered
 * it — the trade route's `requiresAuth` takes them through login and back. The one predicate
 * behind `FindTradesLink` and anything laid out around it. */
export function useCanFindTrades(handle: MaybeRefOrGetter<string>) {
  const auth = useAuthStore()
  return computed(() => {
    if (!auth.sessionResolved) return false
    const own = auth.user?.handle
    return !own || own.toLowerCase() !== toValue(handle).toLowerCase()
  })
}
