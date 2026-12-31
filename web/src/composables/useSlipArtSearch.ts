import { computed, type Ref } from 'vue'
import { keepPreviousData, useInfiniteQuery, useQuery } from '@tanstack/vue-query'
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
    placeholderData: keepPreviousData,
    // A term the search grammar refuses stays refused.
    retry: (count, error) => searchErrorMessage(error) === null && count < 2,
    staleTime: 5 * 60_000,
  })
  const exact = useQuery({
    queryKey: ['slip-art', 'exact', game, exactQuery],
    queryFn: ({ signal }) =>
      previewCards(game, { q: exactQuery.value ?? '', limit: SLIP_ART_PAGE_SIZE }, signal),
    enabled: computed(() => on.value && exactQuery.value !== null),
    placeholderData: keepPreviousData,
    retry: false,
    staleTime: 5 * 60_000,
  })

  const hits = computed<Card[]>(() => {
    if (!on.value) return []
    const lead = exactQuery.value === null ? [] : (exact.data.value?.data ?? [])
    const seen = new Set<string>()
    return [...lead, ...(listing.data.value?.pages.flatMap((page) => page.data) ?? [])].filter(
      (card) => card.has_image && !seen.has(card.id) && seen.add(card.id),
    )
  })
  /** Something to search for, and no answer to it yet (both reads, so the exact names never
   *  push in above results already shown). */
  const pending = computed(
    () =>
      on.value && (listing.isPending.value || (exactQuery.value !== null && exact.isLoading.value)),
  )
  /** The hits shown answer an older term. */
  const stale = computed(
    () => debounced.value !== term.value.trim() || listing.isPlaceholderData.value,
  )
  /** Why the search failed: the grammar's own message, or a generic one. */
  const error = computed(() => {
    if (!on.value || !listing.isError.value) return null
    return searchErrorMessage(listing.error.value) ?? 'The search failed. Please try again.'
  })

  return {
    on,
    hits,
    pending,
    stale,
    error,
    hasMore: listing.hasNextPage,
    loadingMore: listing.isFetchingNextPage,
    loadMore: () => {
      if (listing.hasNextPage.value && !listing.isFetchingNextPage.value) listing.fetchNextPage()
    },
  }
}
