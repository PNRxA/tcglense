import { computed, onBeforeUnmount, onMounted, ref, watch, type Ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { isTypingTarget, overlayOpen, watchMedia } from '@/lib/playDom'
import {
  COVER_PAGE,
  clampPage,
  pageCount,
  pageFromQuery,
  pagePositions,
  pageQueryValue,
  spreadStart,
} from '@/lib/binderPages'

// A binder's page-turning engine: which view is open, how many pages show at once (an open
// binder's two-page spread on a wide screen, one page on a phone), the prev/next steps by
// spread, the arrow keys, and the `?page=` link (1-based, what the card page's "page 3" links
// to). A binder with a front cover (`coverSlots > 0`) has one more view before page 1 — the
// cover, shown alone like a closed binder even on a wide screen (`?page=cover`, and the view
// it opens on with no `?page=`); after it the spreads are pages 1–2, 3–4, … as without one.
// The page maths themselves are lib/binderPages.ts.

export interface BinderPagesInput {
  rows: Ref<number>
  cols: Ref<number>
  /** The binder's cover pocket count (0 = no cover view). */
  coverSlots: Ref<number>
  /** Every filled or reserved slot's position (`usedPositions`). Mount only once the binder
   * has loaded: the `?page=` deep link is read at setup and clamped against this count (the
   * views render the spread only after their query resolves, so it is never a placeholder). */
  positions: Ref<number[]>
  /** A page slot that must stay reachable past those pages — while a landing spot is being
   * picked, the furthest one it may take (`pageCount`'s `reach`); absent or null = none. Only
   * the count of pages offered changes; the page maths are the same. */
  reach?: Ref<number | null>
}

/** Wide enough for two pages of cards side by side. The labelled sidebar takes 232px of it, so
 * at the sidebar's own 1024px the pockets would be too small to use. */
export const SPREAD_MEDIA = '(min-width: 1280px)'

export interface BinderLeaf {
  page: number
  positions: number[]
  blank: boolean
}

export function useBinderPages(input: BinderPagesInput) {
  const route = useRoute()
  const router = useRouter()

  const wide = ref(false)
  watchMedia(SPREAD_MEDIA, wide)
  const perView = computed(() => (wide.value ? 2 : 1))

  const hasCover = computed(() => input.coverSlots.value > 0)
  const count = computed(() =>
    pageCount(
      input.positions.value,
      input.rows.value,
      input.cols.value,
      input.reach?.value ?? null,
    ),
  )
  /** The page asked for: 0-based, or `COVER_PAGE`. */
  const page = ref(pageFromQuery(route.query.page, input.coverSlots.value))

  /** The cover is open (never on a binder without one — that reads page 0). */
  const onCover = computed(() => hasCover.value && page.value === COVER_PAGE)
  /** The first page of the open spread (a lone page on a phone), or `COVER_PAGE`. */
  const start = computed(() =>
    onCover.value ? COVER_PAGE : spreadStart(clampPage(page.value, count.value), perView.value),
  )
  /** The pages on screen, each with its slot positions — none while the cover is open. A
   * spread's right-hand side past the last offered page is a blank leaf (no slots), as the back
   * cover of a real binder would be. */
  const visible = computed(() => {
    const out: BinderLeaf[] = []
    if (onCover.value) return out
    for (let p = start.value; p < start.value + perView.value; p++) {
      const blank = p >= count.value
      out.push({
        page: p,
        positions: blank ? [] : pagePositions(p, input.rows.value, input.cols.value),
        blank,
      })
    }
    return out
  })
  const canPrev = computed(() => !onCover.value && (start.value > 0 || hasCover.value))
  const canNext = computed(() => onCover.value || start.value + perView.value < count.value)

  /** Open `target` (0-based, or `COVER_PAGE`), clamped into what the binder offers. */
  function goTo(target: number) {
    page.value =
      target === COVER_PAGE && hasCover.value ? COVER_PAGE : clampPage(target, count.value)
  }
  function prev() {
    if (!canPrev.value) return
    goTo(start.value === 0 ? COVER_PAGE : start.value - perView.value)
  }
  function next() {
    if (canNext.value) goTo(onCover.value ? 0 : start.value + perView.value)
  }

  /** "Cover" / "Page 3 of 7" / "Pages 3–4 of 7" — the cover is not a numbered page. */
  const label = computed(() => {
    if (onCover.value) return 'Cover'
    const first = start.value + 1
    const last = Math.min(start.value + perView.value, count.value)
    return last > first
      ? `Pages ${first}–${last} of ${count.value}`
      : `Page ${first} of ${count.value}`
  })

  // Keep the link in step (replace — page turns aren't history entries), and follow a
  // `?page=` the router hands us (a card-page link while this binder is already open). A
  // cover gained or lost re-syncs too: page 1 of a binder with a cover is an explicit `?page=1`.
  watch([start, hasCover], ([s]) => {
    const raw = route.query.page
    const value = pageQueryValue(s, input.coverSlots.value)
    // Already reads as this view (an explicit `?page=` naming the landing view is kept).
    if (pageFromQuery(raw, input.coverSlots.value) === s && (raw !== undefined || !value)) return
    void router.replace({ query: { ...route.query, page: value } })
  })
  watch(
    () => route.query.page,
    (raw) => {
      const p = pageFromQuery(raw, input.coverSlots.value)
      if (p === COVER_PAGE) {
        if (!onCover.value) goTo(COVER_PAGE)
      } else if (onCover.value || spreadStart(p, perView.value) !== start.value) goTo(p)
    },
  )

  function onKey(event: KeyboardEvent) {
    if (event.defaultPrevented || event.altKey || event.ctrlKey || event.metaKey) return
    if (isTypingTarget(event.target) || overlayOpen()) return
    if (event.key === 'ArrowLeft') prev()
    else if (event.key === 'ArrowRight') next()
  }
  onMounted(() => window.addEventListener('keydown', onKey))
  onBeforeUnmount(() => window.removeEventListener('keydown', onKey))

  return {
    page,
    perView,
    count,
    start,
    visible,
    onCover,
    hasCover,
    canPrev,
    canNext,
    prev,
    next,
    goTo,
    label,
  }
}
