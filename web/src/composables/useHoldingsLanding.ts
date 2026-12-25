import { computed, toRef, toValue, type MaybeRefOrGetter, type Ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import type { UseQueryReturnType } from '@tanstack/vue-query'
import { useSetsQuery } from '@/composables/useCatalog'
import { useFilteredSetGroups } from '@/composables/useSetGrouping'
import { useCurrency } from '@/composables/useCurrency'
import { groupByYear, partitionPinned } from '@/lib/setGroups'
import type {
  ApiError,
  CardSet,
  CollectionSet,
  CollectionSummary,
  HoldingBreakdown,
  ProductHoldingSummary,
} from '@/lib/api'
import { isOpenInsight, type OpenInsight } from '@/lib/holdingInsights'
import { persistedRef } from '@/lib/persistedRef'
import type { CountNoun } from '@/lib/ownership'
import type { CardListTarget } from '@/composables/useOwnedCountEditor'

/**
 * The per-holding hooks + labels the shared landing binds to. Collection and wish list
 * are landing-page twins (issue #167): they differ only by which summary/held-sets query
 * they read, the route prefix their tiles link under, the SetGroupGrid count noun, and
 * whether the per-set tiles carry a bulk-value slice — everything else (the URL scope
 * toggle, the filter + nested grouping, the featured/year sectioning, the ownership map,
 * the header stats) is identical. This bundles that per-surface config so both views drive
 * the same {@link useHoldingsLanding} composable.
 */
export interface HoldingLandingSurface {
  /** The holding's summary hook (`useCollectionSummaryQuery` / `useWishlistSummaryQuery`). */
  useSummaryQuery: (game: Ref<string>) => UseQueryReturnType<CollectionSummary, ApiError>
  /** The held-sets hook (`useCollectionSetsQuery` / `useWishlistSetsQuery`) — the sets the
   * user holds cards in, both the default mode's list and the per-set overlay. */
  useHeldSetsQuery: (game: Ref<string>) => UseQueryReturnType<{ data: CollectionSet[] }, ApiError>
  /** The sealed-product summary hook: the sealed half of the combined overview, and what says
   * whether the surface holds any sealed products at all. */
  useProductSummaryQuery: (game: Ref<string>) => UseQueryReturnType<ProductHoldingSummary, ApiError>
  /** Which twin this is, for the shared parts that pick a query or their wording off it. */
  list: CardListTarget
  /** The owner's handle on a public, read-only mirror; absent on the reader's own landing. */
  handle?: MaybeRefOrGetter<string>
  /** The breakdown hook (`useCollectionBreakdownQuery` / `useWishlistBreakdownQuery`,
   * issue #680) — where the holding's value sits, for the landing's breakdown panel. The
   * engine gates it on something being held (it is a whole-holdings scan), so the public
   * landings, which have no breakdown read, simply leave it out. */
  useBreakdownQuery?: (
    game: Ref<string>,
    opts: { enabled?: Ref<boolean> },
  ) => UseQueryReturnType<HoldingBreakdown, ApiError>
  /** Route prefix the tiles link under (`/collection`, `/wishlist`, or a public
   * `/u/{handle}`). The engine only hands it on to the shared parts, and a public
   * one moves with the handle. */
  basePath: MaybeRefOrGetter<string>
  /** The SetGroupGrid count noun — `'wanted'` for the wish list, undefined (SetGroupGrid's
   * `'owned'` default) for the collection. */
  countNoun?: CountNoun
  /** Whether the per-set ownership object carries a bulk-value slice — the collection tiles
   * show one, the wish list's (a shopping list) don't. */
  withBulk: boolean
}

/**
 * The shared per-game holding landing: the logic behind GameCollectionView and
 * GameWishlistView, which differ only by the {@link HoldingLandingSurface} passed in. Owns
 * the `?sets=all` URL scope toggle, the mode-switched source set list (held sets by
 * default, the full catalog under "All sets"), the filter + nested grouping pipeline, the
 * featured/year sectioning, the per-set ownership map the tiles overlay, the cards/sealed
 * switch (`?holdings=sealed`), and the summaries the overview is built from. Each view layers only its own surface-specific extras (the collection's sync
 * controls / camera scan / value-history chart) on top. The whole result is handed to
 * `components/holdings/HoldingsLanding.vue`, which draws every landing.
 */
export function useHoldingsLanding(props: { game: string }, surface: HoldingLandingSurface) {
  const game = toRef(props, 'game')
  const money = useCurrency()

  const summaryQuery = surface.useSummaryQuery(game)
  // The sets holding the user's cards — the default mode's list and the per-set overlay
  // either mode shows.
  const heldSetsQuery = surface.useHeldSetsQuery(game)

  const summary = computed(() => summaryQuery.data.value)
  const heldSets = computed(() => heldSetsQuery.data.value?.data ?? [])
  const heldSetsPending = computed(() => heldSetsQuery.isPending.value)

  const productSummaryQuery = surface.useProductSummaryQuery(game)
  const productSummary = computed(() => productSummaryQuery.data.value)

  // Which sets the grid lists: just the held ones (default) or the whole catalog
  // (`?sets=all`). A URL param, like the browse views' `?ghosts`, so the choice survives
  // navigation and the back button.
  const route = useRoute()
  const router = useRouter()
  const showAllSets = computed(() => route.query.sets === 'all')
  function setShowAllSets(on: boolean) {
    const next = { ...route.query }
    if (on) next.sets = 'all'
    else {
      delete next.sets
      // A sealed-only holder's default side flips back to sealed here: stay on the cards.
      if (!showSealed.value && !hasStats.value && hasProductStats.value) next.holdings = 'cards'
    }
    router.replace({ query: next })
  }

  // The FULL public set list (shared, cached with the catalog game view) — the all-sets
  // mode's source, fetched unconditionally so toggling never starts from a spinner.
  const catalogSetsQuery = useSetsQuery(game)
  const catalogSets = computed(() => catalogSetsQuery.data.value?.data ?? [])

  // The active mode's sets, grouped and filterable exactly like the catalog game view:
  // nested sub-sets, instant name/code narrowing, groups kept whole when any member
  // matches (issues #127/#128). One grouping instance over the switched source, so the
  // filter box and header counts track whichever mode is on.
  const sourceSets = computed<CardSet[]>(() =>
    showAllSets.value ? catalogSets.value : heldSets.value,
  )
  const { filter, trimmedFilter, filtering, groups, relatedCount } = useFilteredSetGroups(
    game,
    sourceSets,
  )

  // The active mode's query state, for the loading/error rows.
  const activePending = computed(() =>
    showAllSets.value ? catalogSetsQuery.isPending.value : heldSetsQuery.isPending.value,
  )
  const activeError = computed(() =>
    showAllSets.value ? catalogSetsQuery.isError.value : heldSetsQuery.isError.value,
  )

  // Pinned sets (e.g. Secret Lair) lead as a "Featured" section; the rest break into
  // release-year sections — the same scannable layout as the catalog game view. Used by
  // the all-sets mode only (the held-sets default is a flat newest-first grid).
  const partitioned = computed(() => partitionPinned(groups.value))
  const years = computed(() => groupByYear(partitioned.value.rest))
  const yearLabel = (year: number | null) => (year === null ? 'Unknown year' : String(year))
  const sections = computed(() => {
    const featured = partitioned.value.pinned
    const yearSections = years.value.map((section) => ({
      key: section.year === null ? 'unknown' : String(section.year),
      label: yearLabel(section.year),
      groups: section.groups,
    }))
    return featured.length
      ? [{ key: 'featured', label: 'Featured', groups: featured }, ...yearSections]
      : yearSections
  })

  // Per-set-code held stats each tile shows next to its name: the "N/M owned|wanted"
  // completion count, the "N copies" total, and the preformatted value (null/unpriced sets
  // carry a null the tile omits). Built in one pass and passed to SetGroupGrid as a single
  // `ownership` object; sets the user holds nothing in are simply absent, so in all-sets
  // mode their tiles keep the plain catalog card count. The bulk slice is always computed
  // but only surfaced when `withBulk` is set (the collection): a wish list is a shopping
  // list, so its tiles show only what buying the set's wanted cards would cost.
  const ownership = computed(() => {
    const counts: Record<string, number> = {}
    const copies: Record<string, number> = {}
    const values: Record<string, string | null> = {}
    const bulkValues: Record<string, string | null> = {}
    for (const set of heldSets.value) {
      counts[set.code] = set.owned_cards
      copies[set.code] = set.owned_copies
      values[set.code] = money.formatUsd(set.owned_value_usd)
      bulkValues[set.code] = money.formatUsd(set.owned_bulk_value_usd)
    }
    return surface.withBulk ? { counts, copies, values, bulkValues } : { counts, copies, values }
  })

  // Stats are worth showing only once something is held.
  const hasStats = computed(() => (summary.value?.unique_cards ?? 0) > 0)

  const hasProductStats = computed(() => (productSummary.value?.unique_products ?? 0) > 0)
  const hasAnyHoldings = computed(() => hasStats.value || hasProductStats.value)
  // The overview waits for both kinds, so its headline never shows one kind's value as the total.
  const overviewPending = computed(
    () => summaryQuery.isPending.value || productSummaryQuery.isPending.value,
  )
  // Nothing held, as opposed to nothing known: a failed summary must not read as an empty list.
  const isEmpty = computed(() => !!summary.value && !!productSummary.value && !hasAnyHoldings.value)

  // Which holdings the grid shows, cards or sealed products (`?holdings=sealed`). A sealed-only
  // holder lands on their products; the other choice is always written to the URL.
  const defaultSealed = computed(
    () => !!summary.value && !hasStats.value && hasProductStats.value && !showAllSets.value,
  )
  const showSealed = computed(() => {
    const picked = route.query.holdings
    if (picked === 'sealed') return true
    if (picked === 'cards') return false
    return defaultSealed.value
  })
  function setShowSealed(on: boolean) {
    const next = { ...route.query }
    if (on === defaultSealed.value) delete next.holdings
    else next.holdings = on ? 'sealed' : 'cards'
    router.replace({ query: next })
  }

  // Which section of the insights card is open (`HoldingInsights`), remembered per device and per
  // list; closed to start with. Each section is a rate-limited analytics read that runs only while
  // it is open: the breakdown's is here, gated on something being held too, since it folds every
  // held card server-side. Absent for the public landings.
  const openInsight = persistedRef<OpenInsight>(
    `tcglense_${surface.list}_insight`,
    '',
    isOpenInsight,
  )
  const breakdownEnabled = computed(() => hasStats.value && openInsight.value === 'value')
  const breakdownQuery = surface.useBreakdownQuery?.(game, { enabled: breakdownEnabled })
  const breakdown = computed(() => breakdownQuery?.data.value)
  // The panel's loading/error state, reduced here (like `activePending`/`activeError`) so the
  // twins bind two booleans rather than unwrapping the query object; a surface with no
  // breakdown read is simply never pending.
  const breakdownPending = computed(() => breakdownQuery?.isPending.value ?? false)
  const breakdownError = computed(() => breakdownQuery?.isError.value ?? false)

  return {
    game,
    list: surface.list,
    handle: computed(() => toValue(surface.handle)),
    basePath: computed(() => toValue(surface.basePath)),
    countNoun: surface.countNoun ?? ('owned' as CountNoun),
    withBulk: surface.withBulk,
    hasBreakdown: !!surface.useBreakdownQuery,
    summary,
    productSummary,
    hasProductStats,
    hasAnyHoldings,
    overviewPending,
    isEmpty,
    showSealed,
    setShowSealed,
    heldSets,
    heldSetsPending,
    showAllSets,
    setShowAllSets,
    catalogSets,
    filter,
    trimmedFilter,
    filtering,
    groups,
    relatedCount,
    activePending,
    activeError,
    sections,
    ownership,
    hasStats,
    breakdown,
    breakdownPending,
    breakdownError,
    openInsight,
  }
}

/** What a landing view hands to the shared landing parts (`components/holdings/`). */
export type HoldingsLandingState = ReturnType<typeof useHoldingsLanding>
