import { computed, shallowRef, watch, type Ref } from 'vue'
import { useInfiniteQuery, useQuery } from '@tanstack/vue-query'
import { searchErrorMessage } from '@/composables/useCardSearch'
import { useDebounced } from '@/composables/useDebounced'
import { listCards, previewCards, type Card, type CardPage } from '@/lib/api'
import { slipArtExactQuery, slipArtQuery } from '@/lib/printerSlips'

// The custom token's art search: every artwork of the cards matching a term (the catalog
// listing's own search, `unique:art`), paged — a much-reprinted card has more art than one page
// — with the cards named exactly that first. Cards without an image are left out.

/** Artworks per page (also the exact-name lead, under the preview endpoint's cap of 25). */
export const SLIP_ART_PAGE_SIZE = 24
/** Shortest term searched. */
export const SLIP_ART_MIN_TERM = 2
const DEBOUNCE_MS = 300

export function useSlipArtSearch(game: string, term: Ref<string>, enabled: Ref<boolean>) {
  const debounced = useDebounced(() => term.value.trim(), DEBOUNCE_MS)
  const on = computed(() => enabled.value && debounced.value.length >= SLIP_ART_MIN_TERM)
  const query = computed(() => slipArtQuery(debounced.value))
  const exactQuery = computed(() => slipArtExactQuery(debounced.value))

  const listing = useInfiniteQuery({
    queryKey: ['slip-art', game, query],
    queryFn: ({ pageParam, signal }) =>
      listCards(game, { q: query.value, page: pageParam, pageSize: SLIP_ART_PAGE_SIZE }, signal),
    initialPageParam: 1,
    getNextPageParam: (last: CardPage) => (last.has_more ? last.page + 1 : undefined),
    enabled: on,
    // A term the search grammar refuses stays refused.
    retry: (count, error) => searchErrorMessage(error) === null && count < 2,
    staleTime: 5 * 60_000,
  })
  const exact = useQuery({
    queryKey: ['slip-art', 'exact', game, exactQuery],
    queryFn: ({ signal }) =>
      previewCards(game, { q: exactQuery.value ?? '', limit: SLIP_ART_PAGE_SIZE }, signal),
    enabled: computed(() => on.value && exactQuery.value !== null),
    retry: false,
    staleTime: 5 * 60_000,
  })

  /** One of the two reads has yet to answer this term. */
  const settling = computed(
    () =>
      on.value && (listing.isPending.value || (exactQuery.value !== null && exact.isPending.value)),
  )
  // What the two reads found, once both have answered. Until then the last term's hits stay up
  // whole: neither read's answer may slide in above, or swap out, what someone is about to pick.
  const hits = shallowRef<Card[]>([])
  watch(
    [on, settling, () => listing.data.value, () => exact.data.value, exactQuery],
    () => {
      if (settling.value) return
      const lead = exactQuery.value === null ? [] : (exact.data.value?.data ?? [])
      const found = listing.data.value?.pages.flatMap((page) => page.data) ?? []
      const seen = new Set<string>()
      hits.value = on.value
        ? [...lead, ...found].filter(
            (card) => card.has_image && !seen.has(card.id) && seen.add(card.id),
          )
        : []
    },
    { immediate: true },
  )

  /** No answer yet, and nothing of an older term's to show meanwhile. */
  const pending = computed(() => settling.value && hits.value.length === 0)
  /** The hits shown answer an older term. */
  const stale = computed(() => settling.value || debounced.value !== term.value.trim())
  /** Why the term has no answer: the grammar's own message, or a generic one. A later page that
   *  failed is `moreFailed`, and takes nothing away. */
  const error = computed(() => {
    if (!on.value || !listing.isError.value || listing.data.value) return null
    return searchErrorMessage(listing.error.value) ?? 'The search failed.'
  })

  return {
    on,
    hits,
    pending,
    stale,
    error,
    /** The failure may pass (the grammar's refusals don't). */
    canRetry: computed(
      () => error.value !== null && searchErrorMessage(listing.error.value) === null,
    ),
    retrying: listing.isFetching,
    retry: () => {
      listing.refetch()
    },
    hasMore: listing.hasNextPage,
    loadingMore: listing.isFetchingNextPage,
    moreFailed: listing.isFetchNextPageError,
    loadMore: () => {
      if (listing.hasNextPage.value && !listing.isFetchingNextPage.value) listing.fetchNextPage()
    },
  }
}
