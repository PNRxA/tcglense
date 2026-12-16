import { computed, onBeforeUnmount, onMounted, ref, watch, type Ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { isTypingTarget, overlayOpen, watchMedia } from '@/lib/playDom'
import { clampPage, pageCount, pageFromQuery, pagePositions, spreadStart } from '@/lib/binderPages'

// A binder's page-turning engine: which page is open, how many show at once (an open
// binder's two-page spread on a wide screen, one page on a phone), the prev/next steps by
// spread, the arrow keys, and the `?page=` link (1-based, what the card page's "page 3" links
// to). The page maths themselves are lib/binderPages.ts.

export interface BinderPagesInput {
  rows: Ref<number>
  cols: Ref<number>
  /** Every filled or reserved slot's position (`usedPositions`). Mount only once the binder
   * has loaded: the `?page=` deep link is read at setup and clamped against this count (the
   * views render the spread only after their query resolves, so it is never a placeholder). */
  positions: Ref<number[]>
}

/** Wide enough for two pages of cards side by side. */
export const SPREAD_MEDIA = '(min-width: 1024px)'

export function useBinderPages(input: BinderPagesInput) {
  const route = useRoute()
  const router = useRouter()

  const wide = ref(false)
  watchMedia(SPREAD_MEDIA, wide)
  const perView = computed(() => (wide.value ? 2 : 1))

  const count = computed(() => pageCount(input.positions.value, input.rows.value, input.cols.value))
  const page = ref(pageFromQuery(route.query.page))

  // The first page of the open spread (a lone page on a phone).
  const start = computed(() => spreadStart(clampPage(page.value, count.value), perView.value))
  /** The pages on screen, each with its slot positions. A spread's right-hand side past the
   * last offered page is a blank leaf (no slots), as the back cover of a real binder would be. */
  const visible = computed(() => {
    const out: { page: number; positions: number[]; blank: boolean }[] = []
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
  const canPrev = computed(() => start.value > 0)
  const canNext = computed(() => start.value + perView.value < count.value)

  function goTo(target: number) {
    page.value = clampPage(target, count.value)
  }
  function prev() {
    if (canPrev.value) goTo(start.value - perView.value)
  }
  function next() {
    if (canNext.value) goTo(start.value + perView.value)
  }

  /** "Page 3 of 7" / "Pages 3–4 of 7". */
  const label = computed(() => {
    const first = start.value + 1
    const last = Math.min(start.value + perView.value, count.value)
    return last > first
      ? `Pages ${first}–${last} of ${count.value}`
      : `Page ${first} of ${count.value}`
  })

  // Keep the link in step (replace — page turns aren't history entries), and follow a
  // `?page=` the router hands us (a card-page link while this binder is already open).
  watch(start, (s) => {
    const human = s + 1
    if (pageFromQuery(route.query.page) === s) return
    void router.replace({
      query: { ...route.query, page: human === 1 ? undefined : String(human) },
    })
  })
  watch(
    () => route.query.page,
    (raw) => {
      const p = pageFromQuery(raw)
      if (spreadStart(p, perView.value) !== start.value) goTo(p)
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

  return { page, perView, count, start, visible, canPrev, canNext, prev, next, goTo, label }
}
