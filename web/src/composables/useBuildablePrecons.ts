import type { MaybeRefOrGetter, Ref } from 'vue'
import { keepPreviousData } from '@tanstack/vue-query'
import {
  getBuildablePrecon,
  listBuildablePrecons,
  type BuildablePrecon,
  type BuildablePreconDetail,
  type BuildableSort,
  type Page,
} from '@/lib/api'
import { useAuthedQuery } from '@/lib/queries'

// "What can I build" (issue #762) — the game's precons measured against the reader's
// collection, under one `['collection-buildable', game, …]` family: the ranking the precon
// browse sorts by (and the collection landing shows the top of), and one precon's missing cards for its page's "to finish" panel.
//
// Both are collection analytics reads: the server caches them against the holdings version,
// and the SPA invalidates the family on every collection write — card writes through the
// holdings engine's collection-analytics branch (holdingQueries.ts, which collection imports
// and adding a deck or precon to the collection also go through) and sealed writes through
// the product twin's (productHoldingQueries.ts). They share the per-user Analytics budget with
// the deck analysis panels, so neither fires for a signed-out reader (`useAuthedQuery`), the
// ranking only while a ranking sort is picked or the collection landing's section is open, the detail only once its panel is opened, and
// both trust a cached answer for a while — a write invalidates it regardless.

/** The family's key prefix — what the two holdings seams invalidate. */
export const BUILDABLE_KEY = 'collection-buildable'

/** How long a ranking page or a precon's missing list is trusted without a write between:
 *  holdings writes invalidate it, so this only spares the Analytics budget the re-reads of
 *  paging back and forth or reopening a page. */
export const BUILDABLE_STALE_MS = 10 * 60_000

interface BuildableListOptions {
  page: Ref<number>
  query: Ref<string>
  set: Ref<string>
  includeRelated?: Ref<boolean>
  type: Ref<string>
  sort: Ref<BuildableSort>
  pageSize: number
  enabled?: MaybeRefOrGetter<boolean>
}

/** A page of the ranking, under the browse's own filters and paging. Every reactive input
 *  is in the key; `keepPreviousData` holds the grid up while the next page loads, like the
 *  public browse. */
export function useBuildablePreconsQuery(game: Ref<string>, opts: BuildableListOptions) {
  const options = {
    queryKey: [
      BUILDABLE_KEY,
      game,
      'list',
      opts.query,
      opts.set,
      opts.includeRelated,
      opts.type,
      opts.sort,
      opts.page,
      opts.pageSize,
    ],
    queryFn: (token: string) =>
      listBuildablePrecons(token, game.value, {
        q: opts.query.value || undefined,
        set: opts.set.value || undefined,
        includeRelated: opts.includeRelated?.value || undefined,
        type: opts.type.value || undefined,
        sort: opts.sort.value,
        page: opts.page.value,
        pageSize: opts.pageSize,
      }),
    enabled: opts.enabled,
    placeholderData: keepPreviousData,
    staleTime: BUILDABLE_STALE_MS,
  }
  return useAuthedQuery<Page<BuildablePrecon>>(options)
}

/** One precon's ranking row and missing cards. `enabled` is the panel's open state, so a
 *  page view that never opens it never spends the Analytics budget. A 404 (the slug left the
 *  catalog) is terminal. */
export function useBuildablePreconQuery(
  game: Ref<string>,
  slug: Ref<string>,
  enabled?: MaybeRefOrGetter<boolean>,
) {
  const options = {
    queryKey: [BUILDABLE_KEY, game, 'precon', slug],
    queryFn: (token: string) => getBuildablePrecon(token, game.value, slug.value),
    enabled,
    retry: false,
    staleTime: BUILDABLE_STALE_MS,
  }
  return useAuthedQuery<BuildablePreconDetail>(options)
}
