import type { Ref } from 'vue'
import {
  getCollection,
  getCollectionBreakdown,
  getCollectionEntry,
  getCollectionMovers,
  getCollectionOwned,
  getCollectionProductCounts,
  getCollectionProductEntry,
  getCollectionProducts,
  getCollectionProductSets,
  getCollectionProductSummary,
  getCollectionRotation,
  getCollectionSetDrops,
  getCollectionSets,
  getCollectionSetSubtypes,
  getCollectionSummary,
  getCollectionValueChange,
  setCollectionEntry,
  setCollectionProductEntry,
} from '@/lib/api'
import type {
  CollectionMovers,
  CollectionRotation,
  CollectionValueChange,
  MoverMinPrice,
  MoverWindow,
} from '@/lib/api'
import { makeHoldingQueries, type SetHoldingVars } from '@/composables/holdingQueries'
import {
  makeProductHoldingQueries,
  PRODUCT_HOLDING_PAGE_SIZE,
} from '@/composables/productHoldingQueries'
import { useAuthedQuery } from '@/lib/queries'

// Server state for the signed-in user's card collection — the `['collection', …]`
// query-key family. All the read hooks, the browse-badge counts hook, the invalidation
// helper, and the set-entry mutation are the shared holding composables (see
// `holdingQueries.ts`); this module instantiates that factory with the collection api
// functions and re-exports each member under its existing name/signature. The collection
// is the bulk-threshold-carrying instance (its summary/sets keys+calls thread the user's
// bulk-value cutoff) and the one that also invalidates the collection analytics keys.
const queries = makeHoldingQueries({
  prefix: 'collection',
  countsKey: 'collection-owned',
  getList: getCollection,
  getSetDrops: getCollectionSetDrops,
  getSetSubtypes: getCollectionSetSubtypes,
  getSummary: getCollectionSummary,
  getSets: getCollectionSets,
  getBreakdown: getCollectionBreakdown,
  getEntry: getCollectionEntry,
  getCounts: getCollectionOwned,
  setEntry: setCollectionEntry,
  withBulkThreshold: true,
  invalidateCollectionAnalytics: true,
  deferListRefetch: false,
})

/**
 * Refresh every view that depends on the collection contents after any collection write
 * — a per-card edit or a completed import/sync. Covers the grid, the summary header, the
 * per-card owned-count steppers, the by-drop owned-cards view, the per-set landing tiles
 * (ownership per set can change broadly), the collection value history, the movers panel,
 * and the browse-grid owned-count badges. Pass `entryId` to scope the per-card entry invalidation
 * to the edited card; an import touches many cards, so it invalidates the whole game.
 */
export const invalidateCollectionData = queries.invalidate

/** A page of the user's owned cards for a game. See `holdingQueries.useListQuery`. */
export const useCollectionQuery = queries.useListQuery

/** A page (by drop) of the user's owned cards in a drop-grouped set (e.g. Secret Lair). */
export const useCollectionDropsQuery = queries.useDropsQuery

/** A page (by sub-type) of the user's owned cards in a set, grouped by card treatment. */
export const useCollectionSubtypesQuery = queries.useSubtypesQuery

/** Aggregate stats for the collection, optionally scoped to one set (carries the
 * bulk-threshold preference). */
export const useCollectionSummaryQuery = queries.useSummaryQuery

/** The sets the user owns cards in (newest first) — the per-set collection landing. */
export const useCollectionSetsQuery = queries.useSetsQuery

/** Where the collection's value sits — by rarity, colour, card type and finish, plus the
 * top holdings by held value (issue #680). Carries the bulk-threshold preference. */
export const useCollectionBreakdownQuery = queries.useBreakdownQuery

/** How many copies of one card the signed-in user owns — for the card-detail controls. */
export const useCollectionEntryQuery = queries.useEntryQuery

/** Owned counts for the cards currently being browsed — the collection browse badges. */
export const useOwnedCounts = queries.useCounts

/** Variables for a collection write: which card, and the desired absolute counts. */
export type SetCollectionVars = SetHoldingVars

/** Set the owned counts for a card, then invalidate the dependent collection views. */
export const useSetCollectionEntryMutation = queries.useSetEntryMutation

const productQueries = makeProductHoldingQueries({
  prefix: 'collection',
  invalidateAnalytics: true,
  getList: getCollectionProducts,
  getListSets: getCollectionProductSets,
  getEntry: getCollectionProductEntry,
  getSummary: getCollectionProductSummary,
  getCounts: getCollectionProductCounts,
  setEntry: setCollectionProductEntry,
})

export const COLLECTION_PRODUCT_PAGE_SIZE = PRODUCT_HOLDING_PAGE_SIZE
export const useCollectionProductsQuery = productQueries.useProductsQuery
export const useCollectionProductSetsQuery = productQueries.useProductSetsQuery
export const useCollectionProductEntryQuery = productQueries.useEntryQuery
export const useCollectionProductSummaryQuery = productQueries.useSummaryQuery
export const useCollectionProductCounts = productQueries.useCounts
export const invalidateCollectionProducts = productQueries.invalidate
export type SetCollectionProductVars = SetHoldingVars
export const useSetCollectionProductEntryMutation = productQueries.useSetEntryMutation

/** The signed-in user's separate singles/sealed gain/loss movements for the collection
 * landing's movers panel, scoped to the active `window` and the `%` lists' `minPrice` floor.
 * Only that date range is fetched (and cached, keyed by window and floor), so switching to a
 * new window or floor pays one request while switching back to an already-viewed one is
 * instant off the client cache; the Singles/Sealed and $/% switches stay pure client-side
 * toggles since both kinds and both rankings are returned for each window. */
export function useCollectionMoversQuery(
  game: Ref<string>,
  window: Ref<MoverWindow>,
  minPrice: Ref<MoverMinPrice>,
  opts: { enabled?: Ref<boolean> } = {},
) {
  const options = {
    // `window` and `minPrice` are refs inside the key (not `.value`) so a change refetches —
    // see the footgun note in `lib/queries.ts`. The `['collection-movers', game]` prefix is
    // what holding writes invalidate.
    queryKey: ['collection-movers', game, window, minPrice],
    queryFn: (token: string) =>
      getCollectionMovers(token, game.value, window.value, minPrice.value),
    // The panel rests collapsed; it hands its open state in so a collapsed panel never
    // fetches.
    enabled: opts.enabled,
  }
  return useAuthedQuery<CollectionMovers>(options)
}

/** The collection's movement over `window` — the signed delta the landing shows under its
 * total, card and sealed values. One request per window (two point-seeks per held item
 * server-side, analytics-cached between edits and captures), cached per window so switching
 * back is instant; the caller gates it on something being held so an empty collection never
 * pays for it. Invalidated with the other collection analytics after any holdings write. */
export function useCollectionValueChangeQuery(
  game: Ref<string>,
  window: Ref<MoverWindow>,
  opts: { enabled?: Ref<boolean> } = {},
) {
  const options = {
    // `window` is a ref inside the key (not `.value`) so a change refetches — see the footgun
    // note in `lib/queries.ts`.
    queryKey: ['collection-value-change', game, window],
    queryFn: (token: string) => getCollectionValueChange(token, game.value, window.value),
    enabled: opts.enabled,
  }
  return useAuthedQuery<CollectionValueChange>(options)
}

/** What the user owns that is about to leave Standard: the landing's rotation banner. `null`
 * when the server has nothing to warn about. Invalidated with the other collection analytics
 * after any holdings write. */
export function useCollectionRotationQuery(game: Ref<string>) {
  const options = {
    queryKey: ['collection-rotation', game],
    queryFn: (token: string) => getCollectionRotation(token, game.value),
  }
  return useAuthedQuery<{ data: CollectionRotation | null }>(options)
}
