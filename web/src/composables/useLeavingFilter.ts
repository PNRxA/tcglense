import { computed, type ComputedRef } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { patchQuery } from '@/composables/useCardSearch'
import { LEAVING_QUERY_KEY, LEAVING_STANDARD } from '@/lib/rotation'

/**
 * The collection browse's "leaving Standard" filter, backed by `?leaving=standard` like
 * {@link useCopiesFilter}'s keys: its own query param on the holdings listing, never part of
 * `q`, merged into the URL so the other keys survive, and restarting paging when it is dropped.
 * It is turned on by a link (the landing's rotation banner), so there is only a `clear`.
 */
export function useLeavingFilter(): { leaving: ComputedRef<boolean>; clear: () => void } {
  const route = useRoute()
  const router = useRouter()
  const leaving = computed(() => route.query[LEAVING_QUERY_KEY] === LEAVING_STANDARD)
  function clear() {
    patchQuery(route, router, { [LEAVING_QUERY_KEY]: undefined, page: undefined })
  }
  return { leaving, clear }
}
