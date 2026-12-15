// The virtual binder's pure paging model: a holdings list laid out as 9-pocket pages (3×3),
// one page at a time on a narrow screen or a two-page spread (pages 2k-1 and 2k side by side)
// on a wide one. Page numbers the user sees are always binder pages of nine; a spread is
// fetched as one 18-row page of the same list, which lines up exactly because a spread always
// starts on an odd page. Kept free of Vue so the arithmetic is unit-tested on its own —
// `composables/useBinder.ts` is the reactive engine over it.

/** Pockets on one binder page — a standard 9-pocket (3×3) sleeve. */
export const POCKETS_PER_PAGE = 9

/** Pages on screen at once: one page (narrow) or a two-page spread (wide). */
export type PagesPerView = 1 | 2

/** The binder's two orders, as they ride the URL (`?sort=set|color`). */
export type BinderSort = 'set' | 'color'

export const BINDER_SORT_OPTIONS: readonly { value: BinderSort; label: string }[] = [
  { value: 'set', label: 'Set' },
  { value: 'color', label: 'Colour' },
]

export const BINDER_DEFAULT_SORT: BinderSort = 'set'

/** Each binder order's holdings-list sort, as the `field:dir` value `toSortParam` splits:
 * `set` is the shared set-code-then-collector-number sort; `color` is the API's `wubrg` key
 * (W, U, B, R, G, multicoloured, colourless, lands last — each band by name), not its
 * colour-count `color` sort, which a binder doesn't read like. */
const SORT_PARAM: Record<BinderSort, string> = {
  set: 'set:asc',
  color: 'wubrg:asc',
}

/** The binder order a raw `?sort=` names, else the default (an unknown value clamps). */
export function readBinderSort(raw: unknown): BinderSort {
  return BINDER_SORT_OPTIONS.some((option) => option.value === raw)
    ? (raw as BinderSort)
    : BINDER_DEFAULT_SORT
}

/** The list endpoint's `field:dir` sort for a binder order. */
export function binderSortParam(sort: BinderSort): string {
  return SORT_PARAM[sort]
}

/** A raw `?page=` as a binder page number: a positive integer, else page 1. */
export function readBinderPage(raw: unknown): number {
  const n = Number(raw)
  return Number.isInteger(n) && n > 1 ? n : 1
}

/** How many binder pages `total` holdings fill — at least one, so an empty binder still
 * opens on a (blank) page 1. */
export function binderPageCount(total: number): number {
  return Math.max(1, Math.ceil(Math.max(0, total) / POCKETS_PER_PAGE))
}

/** The first page of the view `page` sits in: the page itself one-up, the odd page of its
 * spread two-up (page 4 opens the 3–4 spread). */
export function viewStart(page: number, perView: PagesPerView): number {
  const p = Math.max(1, Math.floor(page))
  return perView === 2 ? p - ((p - 1) % 2) : p
}

/** The page numbers a view shows, left to right. A spread whose right-hand page is past the
 * last page still shows two pages — the right one a blank page of empty sleeves — so the
 * spread keeps its shape; `null` marks that page as having no number. */
export function viewPages(
  page: number,
  perView: PagesPerView,
  pageCount: number,
): (number | null)[] {
  const start = viewStart(page, perView)
  return Array.from({ length: perView }, (_, i) => {
    const n = start + i
    return n <= pageCount ? n : null
  })
}

/** The list request behind a view: one page of 9 one-up, one page of 18 two-up — the
 * 18-row page `k` is exactly binder pages 2k-1 and 2k. */
export function viewFetch(page: number, perView: PagesPerView): { page: number; pageSize: number } {
  const start = viewStart(page, perView)
  return {
    page: (start - 1) / perView + 1,
    pageSize: POCKETS_PER_PAGE * perView,
  }
}

/** The 9 pockets of the `index`-th page in a fetched view, padded with `null` (an empty
 * sleeve) past the last holding. */
export function pocketsFor<T>(rows: readonly T[], index: number): (T | null)[] {
  const slice = rows.slice(index * POCKETS_PER_PAGE, (index + 1) * POCKETS_PER_PAGE)
  return Array.from({ length: POCKETS_PER_PAGE }, (_, i) => slice[i] ?? null)
}

/** The page to turn to from `page` by one view backwards (`-1`) or forwards (`1`), clamped
 * to the binder; the result is the first page of the new view. */
export function turnPage(
  page: number,
  delta: -1 | 1,
  perView: PagesPerView,
  pageCount: number,
): number {
  const lastStart = viewStart(pageCount, perView)
  const next = viewStart(page, perView) + delta * perView
  return Math.min(Math.max(1, next), lastStart)
}

/** Whether a turn in `delta`'s direction goes anywhere. */
export function canTurn(
  page: number,
  delta: -1 | 1,
  perView: PagesPerView,
  pageCount: number,
): boolean {
  return turnPage(page, delta, perView, pageCount) !== viewStart(page, perView)
}

/** The "Page X of Y" line: "Page 3 of 10" one-up, "Pages 3–4 of 10" for a spread (or just
 * "Page 5 of 5" when the spread's right-hand page is blank). */
export function viewLabel(pages: readonly (number | null)[], pageCount: number): string {
  const numbered = pages.filter((n): n is number => n !== null)
  if (numbered.length > 1)
    return `Pages ${numbered[0]}–${numbered[numbered.length - 1]} of ${pageCount}`
  return `Page ${numbered[0] ?? 1} of ${pageCount}`
}

/** The query string a binder link carries: the order when it isn't the default, the page when
 * past the first — so a link opens where it was copied. */
export function binderQuery(sort: BinderSort, page = 1): string {
  const params = new URLSearchParams()
  if (sort !== BINDER_DEFAULT_SORT) params.set('sort', sort)
  if (page > 1) params.set('page', String(page))
  const query = params.toString()
  return query ? `?${query}` : ''
}

/** The binder page's path under a public collection (`/u/{handle}/{game}` + this), in `sort`'s
 * order from `page` — the share link's suffix. */
export function binderSharePath(sort: BinderSort, page = 1): string {
  return `/binder${binderQuery(sort, page)}`
}
