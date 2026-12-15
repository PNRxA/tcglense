import { computed, ref, watch, type Ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { getWishlistTrade, type TradeMatches, type TradeMode } from '@/lib/api'
import { useAuthedQuery } from '@/lib/queries'
import {
  handleName,
  parseTradeHandle,
  parseTradeMode,
  tradeErrorKind,
  tradePath,
  type TradeErrorKind,
} from '@/lib/trade'
import { useAuthStore } from '@/stores/auth'

// The trade matcher: the caller's wish list against a friend's public collection, both ways,
// under one `['wishlist-trade', game, handle, mode]` family. It reads the caller's wish list
// AND collection, so every card-holding write invalidates it — the holdings engine's
// `invalidate` (holdingQueries.ts) for both surfaces, which collection imports and "add a
// deck to the collection" also go through. The friend's side changes without us knowing;
// `staleTime` bounds how long a revisit trusts it. Sealed products don't trade here.

/** The family's key prefix — what the holdings seam invalidates. A `wishlist*` head, so an
 *  identity change wipes it with the other per-user reads (`useAuthCacheReset`). */
export const TRADE_KEY = 'wishlist-trade'

/** How long a match is trusted without a write of ours in between: the friend's holdings
 *  can move under it, and each read is an Analytics-class whole-holdings scan. */
export const TRADE_STALE_MS = 2 * 60_000

/** The match between the caller and the owner of `handle` (no read while it's `null`). */
export function useTradeQuery(game: Ref<string>, handle: Ref<string | null>, mode: Ref<TradeMode>) {
  const options = {
    queryKey: [TRADE_KEY, game, handle, mode],
    queryFn: (token: string) => getWishlistTrade(token, game.value, handle.value ?? '', mode.value),
    enabled: computed(() => handle.value !== null),
    staleTime: TRADE_STALE_MS,
  }
  return useAuthedQuery<TradeMatches>(options)
}

/**
 * The trade page's engine. The friend's handle is the route's last segment and the mode its
 * `?mode=` (absent = `card`), so a match is a link and the back button undoes a change; the
 * handle box is a draft submitted into the URL. A handle that is the caller's own is answered
 * here (the API's 422) without spending the read.
 */
export function useTradeMatcher(game: Ref<string>, handleParam: Ref<string | undefined>) {
  const route = useRoute()
  const router = useRouter()
  const auth = useAuthStore()

  const rawHandle = computed(() => handleParam.value?.trim() || null)
  const handle = computed(() => (rawHandle.value ? parseTradeHandle(rawHandle.value) : null))
  /** The URL names something that isn't a handle (a hand-edited link). */
  const invalidHandle = computed(() => rawHandle.value !== null && handle.value === null)
  const isSelf = computed(
    () =>
      handle.value !== null &&
      !!auth.user?.handle &&
      auth.user.handle.toLowerCase() === handle.value.toLowerCase(),
  )

  const mode = computed<TradeMode>({
    get: () => parseTradeMode(route.query),
    set: (next) => {
      void router.replace({
        query: { ...route.query, mode: next === 'card' ? undefined : next },
      })
    },
  })

  const draft = ref(rawHandle.value ?? '')
  const draftError = ref<string | null>(null)
  watch(rawHandle, (next) => {
    draft.value = next ?? ''
    draftError.value = null
  })

  function submit() {
    const parsed = parseTradeHandle(draft.value)
    if (!parsed) {
      draftError.value = 'Enter a handle like alice-0001, or paste a link to their profile.'
      return
    }
    draftError.value = null
    void router.push({
      path: tradePath(game.value, parsed),
      query: mode.value === 'card' ? {} : { mode: mode.value },
    })
  }

  const queriedHandle = computed(() => (isSelf.value ? null : handle.value))
  const query = useTradeQuery(game, queriedHandle, mode)
  const matches = computed(() => (queriedHandle.value ? query.data.value : undefined))

  const errorKind = computed<TradeErrorKind | null>(() => {
    if (isSelf.value) return 'self'
    if (!queriedHandle.value || !query.isLoadingError.value) return null
    return tradeErrorKind(query.error.value?.status)
  })
  /** The friend as the page names them: the canonical handle once the server answered. */
  const friendHandle = computed(() => matches.value?.handle ?? handle.value)
  const friend = computed(() => (friendHandle.value ? handleName(friendHandle.value) : ''))
  const loading = computed(() => queriedHandle.value !== null && query.isPending.value)

  return {
    handle,
    invalidHandle,
    mode,
    draft,
    draftError,
    submit,
    query,
    matches,
    loading,
    errorKind,
    friendHandle,
    friend,
  }
}
