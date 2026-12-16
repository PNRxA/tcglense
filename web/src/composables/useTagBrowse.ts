import { computed, type Ref } from 'vue'
import { useQuery } from '@tanstack/vue-query'
import { useCardSearch } from '@/composables/useCardSearch'
import { useClampPage } from '@/composables/useClampPage'
import { browseTags, type Page, type TagEntry } from '@/lib/api'
import { STRUCTURAL_CATALOG_STALE_MS } from '@/lib/queryClient'
import {
  DEFAULT_TAG_BROWSE_SORT,
  TAG_BROWSE_PAGE_SIZE,
  TAG_BROWSE_SORT_KEYS,
  tagBrowseParams,
  tagKindFor,
  type TagBrowseKind,
} from '@/lib/tagBrowse'

/**
 * The tag browser's state and read. The search, sort and page live in the URL (`?q=`,
 * `?sort=`, `?page=` — the catalog list views' own `useCardSearch`, so the box is debounced
 * and a new search or sort restarts paging), so a view is shareable and Back-safe. One
 * server-side page per read — the vocabulary runs to thousands of tags, never fetched whole —
 * with the previous page (of the same vocabulary) held while the next loads (no flash; the pager spins instead), and the
 * page clamped back into range once the real total is known.
 */
export function useTagBrowse(game: Ref<string>, kind: Ref<TagBrowseKind>) {
  const {
    searchInput,
    query: q,
    page,
    sort,
  } = useCardSearch(DEFAULT_TAG_BROWSE_SORT, TAG_BROWSE_SORT_KEYS)
  const params = computed(() => tagBrowseParams(sort.value, page.value, q.value))

  const read = useQuery<Page<TagEntry>>({
    queryKey: ['tag-browse', game, kind, params],
    queryFn: ({ signal }) => browseTags(tagKindFor(kind.value), game.value, params.value, signal),
    staleTime: STRUCTURAL_CATALOG_STALE_MS,
    // Hold the previous page only within one vocabulary: the other kind's tags must never
    // show under this kind's heading while its first page loads.
    placeholderData: (
      previous: Page<TagEntry> | undefined,
      previousQuery: { queryKey: readonly unknown[] } | undefined,
    ) =>
      previousQuery?.queryKey[1] === game.value && previousQuery.queryKey[2] === kind.value
        ? previous
        : undefined,
  })

  useClampPage(page, () => ({
    ready: read.isSuccess.value && !read.isPlaceholderData.value,
    total: read.data.value?.total ?? 0,
    pageSize: TAG_BROWSE_PAGE_SIZE,
  }))

  return { searchInput, q, page, sort, read }
}
