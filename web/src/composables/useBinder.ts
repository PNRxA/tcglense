import { computed, onScopeDispose, ref, type Ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import type { CollectionEntry } from '@/lib/api'
import { ApiError } from '@/lib/api'
import type { useCollectionQuery } from '@/composables/useCollection'
import { patchQuery } from '@/composables/useCardSearch'
import { useClampPage } from '@/composables/useClampPage'
import {
  BINDER_DEFAULT_SORT,
  BINDER_SORT_OPTIONS,
  binderPageCount,
  binderSortParam,
  canTurn,
  pocketsFor,
  readBinderPage,
  readBinderSort,
  turnPage,
  viewFetch,
  viewLabel,
  viewPages,
  viewStart,
  type BinderSort,
  type PagesPerView,
} from '@/lib/binder'

// The virtual binder's reactive engine: a holdings list laid out as 9-pocket pages, one page
// on a narrow screen or a two-page spread on a wide one. It is parametrised on the holding's
// own flat-list hook (`useListQuery`) — the collection's `useCollectionQuery`, or a public
// collection's `usePublicCollectionQuery` with the handle bound in a closure — so the same
// engine serves the authed and public binders, and the wish list could adopt it by passing its
// `useWishlistQuery`. The paging arithmetic is `lib/binder.ts`; this file wires it to the URL
// (`?sort=set|color&page=N`, so a shared link opens on the same order and page), the viewport
// width and the arrow keys.

/** Wide enough for a two-page spread (Tailwind's `lg`). Below it the binder shows one page. */
const SPREAD_QUERY = '(min-width: 1024px)'

/** One binder page in the current view: its number (`null` for the blank right-hand page of
 * a final spread) and its nine pockets (`null` = an empty sleeve). */
export interface BinderPage {
  number: number | null
  pockets: (CollectionEntry | null)[]
}

export interface BinderSource {
  /** The holding's flat list hook — the same signature as the collection's. */
  useListQuery: typeof useCollectionQuery
}

/** Whether the viewport fits a spread, kept live across resizes/rotations. Without
 * `matchMedia` (jsdom) the binder stays one-up. */
function useSpreadWidth(): Ref<boolean> {
  const wide = ref(false)
  if (typeof window !== 'undefined' && typeof window.matchMedia === 'function') {
    const media = window.matchMedia(SPREAD_QUERY)
    wide.value = media.matches
    const onChange = (event: MediaQueryListEvent) => {
      wide.value = event.matches
    }
    media.addEventListener('change', onChange)
    onScopeDispose(() => media.removeEventListener('change', onChange))
  }
  return wide
}

/** A key press the binder must leave alone: typing in a field, a modifier chord, or anything
 * inside a dialog/popover (the card-detail modal steps its own prev/next on the arrows). */
function ignoredKey(event: KeyboardEvent): boolean {
  if (event.defaultPrevented || event.altKey || event.ctrlKey || event.metaKey) return true
  const target = event.target
  if (!(target instanceof HTMLElement)) return false
  if (target.isContentEditable) return true
  if (target.closest('input, textarea, select, [role="dialog"], [role="menu"]')) return true
  return false
}

export function useBinder(game: Ref<string>, source: BinderSource) {
  const route = useRoute()
  const router = useRouter()
  const patch = (changes: Record<string, string | undefined>) => patchQuery(route, router, changes)

  const wide = useSpreadWidth()
  const perView = computed<PagesPerView>(() => (wide.value ? 2 : 1))

  const page = computed({
    get: () => readBinderPage(route.query.page),
    set: (value: number) => patch({ page: value > 1 ? String(value) : undefined }),
  })
  const sort = computed<BinderSort>({
    get: () => readBinderSort(route.query.sort),
    // A new order restarts the binder at page 1 — page 7 of the set order is meaningless in
    // the colour order.
    set: (value) =>
      patch({ sort: value === BINDER_DEFAULT_SORT ? undefined : value, page: undefined }),
  })

  const fetch = computed(() => viewFetch(page.value, perView.value))
  const listQuery = source.useListQuery(
    game,
    computed(() => fetch.value.page),
    ref(''),
    computed(() => binderSortParam(sort.value)),
    undefined,
    { pageSize: computed(() => fetch.value.pageSize) },
  )

  const rows = computed(() => listQuery.data.value?.data ?? [])
  const total = computed(() => listQuery.data.value?.total ?? 0)
  const pageCount = computed(() => binderPageCount(total.value))
  const isPending = computed(() => listQuery.isPending.value)
  const isError = computed(() => listQuery.isError.value)
  // A private or unknown public binder (the public list's uniform 404).
  const notFound = computed(
    () => listQuery.error.value instanceof ApiError && listQuery.error.value.status === 404,
  )
  // A page turn in flight over the previous view (keepPreviousData holds it up meanwhile).
  const updating = computed(
    () => listQuery.isFetching.value && listQuery.isPlaceholderData.value === true,
  )

  // A shared/stale link past the last page lands on the last view instead of empty sleeves.
  useClampPage(page, () => ({
    ready: listQuery.isSuccess.value && !listQuery.isPlaceholderData.value,
    total: total.value,
    pageSize: 9,
  }))

  const pages = computed<BinderPage[]>(() =>
    viewPages(page.value, perView.value, pageCount.value).map((number, index) => ({
      number,
      pockets: number === null ? pocketsFor([], 0) : pocketsFor(rows.value, index),
    })),
  )
  const label = computed(() =>
    viewLabel(
      pages.value.map((p) => p.number),
      pageCount.value,
    ),
  )
  const canPrev = computed(() => canTurn(page.value, -1, perView.value, pageCount.value))
  const canNext = computed(() => canTurn(page.value, 1, perView.value, pageCount.value))

  function turn(delta: -1 | 1) {
    if (!canTurn(page.value, delta, perView.value, pageCount.value)) return
    page.value = turnPage(page.value, delta, perView.value, pageCount.value)
  }
  const prev = () => turn(-1)
  const next = () => turn(1)

  // The arrow keys turn the page — unless the card-detail modal is open over the binder (it
  // owns the arrows then, stepping through the visible cards) or focus is somewhere that reads
  // them itself.
  if (typeof window !== 'undefined') {
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== 'ArrowLeft' && event.key !== 'ArrowRight') return
      if (route.query.card || route.query.product || ignoredKey(event)) return
      event.preventDefault()
      turn(event.key === 'ArrowLeft' ? -1 : 1)
    }
    window.addEventListener('keydown', onKey)
    onScopeDispose(() => window.removeEventListener('keydown', onKey))
  }

  /** The card ids in view, left page then right, for the detail modal's prev/next. */
  const visibleCardIds = computed(() =>
    pages.value.flatMap((p) => p.pockets.flatMap((entry) => (entry ? [entry.card.id] : []))),
  )

  return {
    sort,
    sortOptions: BINDER_SORT_OPTIONS,
    page,
    perView,
    pages,
    label,
    total,
    pageCount,
    canPrev,
    canNext,
    prev,
    next,
    isPending,
    isError,
    notFound,
    updating,
    visibleCardIds,
    /** The first page of the current view (the page a share link should open on). */
    viewStartPage: computed(() => viewStart(page.value, perView.value)),
  }
}
