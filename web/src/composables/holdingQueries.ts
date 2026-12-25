import { computed, ref, type Ref } from 'vue'
import { keepPreviousData, useQueryClient, type QueryClient } from '@tanstack/vue-query'
import type {
  ApiError,
  Card,
  CollectionDropGroupPage,
  CollectionDropsParams,
  CollectionListParams,
  CollectionPage,
  CollectionQuantities,
  CollectionSet,
  CollectionSubtypeGroupPage,
  CollectionSummary,
  HoldingBreakdown,
  OwnedCountsMap,
} from '@/lib/api'
import { BUILDABLE_KEY } from '@/composables/useBuildablePrecons'
import { CARD_PAGE_SIZE, DROP_PAGE_SIZE, SUBTYPE_PAGE_SIZE } from '@/composables/useCatalog'
import {
  deferHoldingRefetch,
  isHoldingListFrozen,
  refetchUnlessFrozen,
} from '@/composables/holdingListFreeze'
import { COLLECTION_DEFAULT_SORT, toSortParam } from '@/lib/cardSort'
import { EMPTY_COPIES_FILTER, copiesFilterParams, type CopiesFilter } from '@/lib/holdingsFilter'
import { useAuthedMutation, useAuthedQuery } from '@/lib/queries'
import { useAuthStore } from '@/stores/auth'
import { useBulkThresholdStore } from '@/stores/bulkThreshold'

// ---------- Shared holding query composables ----------
//
// Collections and the wish list are independent tables that share the exact same holding
// shape and the exact same six read hooks (list, drops, subtypes, summary, sets, entry),
// the browse-badge counts hook, the invalidation helper, and the set-entry mutation. The
// two families differ only by: the query-key prefix (`'collection'` vs `'wishlist'` — the
// prefixes are load-bearing both for cache isolation and for `useAuthCacheReset`'s
// wholesale wipe), the underlying api functions, the batch-counts key suffix
// (`collection-owned` vs `wishlist-counts`), the collection threading its bulk-threshold
// preference into the summary/sets keys+calls, and the collection invalidating an extra
// `collection-value-history` key. `useCollection.ts` and `useWishlist.ts` each instantiate
// this factory and re-export its members under their existing names/signatures.
//
// The option objects are built as intermediate variables rather than inline literals on
// purpose: TanStack's deeply-reactive option types make an inline literal trip
// excess-property checks through the `useAuthed*` wrappers (see `lib/queries.ts`), so a
// plain variable (with explicit callback param types) is the clean way to pass them.

/** Variables for a holding write: which card, and the desired absolute counts. */
export interface SetHoldingVars {
  game: string
  id: string
  quantity: number
  foil_quantity: number
}

/** The per-holding configuration a factory instance is built from. */
export interface HoldingQueriesConfig {
  /** Query-key prefix — `'collection'` or `'wishlist'`. Every key family derives from it. */
  prefix: 'collection' | 'wishlist'
  /** Batch-counts key suffix: `'collection-owned'` for a collection, `'wishlist-counts'`
   * for the wish list (the leaf differs, so this is not `${prefix}-…`). */
  countsKey: string
  getList: (token: string, game: string, params?: CollectionListParams) => Promise<CollectionPage>
  getSetDrops: (
    token: string,
    game: string,
    code: string,
    params?: CollectionDropsParams,
  ) => Promise<CollectionDropGroupPage>
  getSetSubtypes: (
    token: string,
    game: string,
    code: string,
    params?: CollectionDropsParams,
  ) => Promise<CollectionSubtypeGroupPage>
  getSummary: (
    token: string,
    game: string,
    set?: string,
    includeRelated?: boolean,
    bulkMaxCents?: number,
  ) => Promise<CollectionSummary>
  getSets: (
    token: string,
    game: string,
    bulkMaxCents?: number,
  ) => Promise<{ data: CollectionSet[] }>
  /** The breakdown read (issue #680): where the holding's value sits. The collection
   * threads its bulk-threshold preference through, like the summary. */
  getBreakdown: (token: string, game: string, bulkMaxCents?: number) => Promise<HoldingBreakdown>
  getEntry: (token: string, game: string, id: string) => Promise<CollectionQuantities>
  getCounts: (token: string, game: string, ids: string[]) => Promise<OwnedCountsMap>
  setEntry: (
    token: string,
    game: string,
    id: string,
    body: CollectionQuantities,
  ) => Promise<CollectionQuantities>
  /** Collection only: thread the bulk-threshold preference into summary/sets keys+calls. */
  withBulkThreshold: boolean
  /** Collection only: also invalidate every read *derived from* the collection on a write —
   * the value history, the movers, the decks' "from your collection" suggestions (issue
   * #684), the decks' shared-cards read and the precons' "what can I build" ranking + missing
   * lists (issue #762), which a card owned or sold changes. */
  invalidateCollectionAnalytics: boolean
  /** Wish list only: freeze the browse view's tile order until the next navigation, so a
   * per-card count edit never resorts the recency-sorted (`updated:desc`) tiles out from under
   * an open quick-add popover (issue #364 follow-up). The grid sources its count chips and its
   * "N wanted" heart from the order-independent `collection-owned` / `wishlist-counts` overlays
   * (which the same write refetches, repainting the tiles in place), so the list is needed only
   * for membership + order. This flag is the complete "hold the visible list still" contract; it
   * does three things when set:
   *   - `invalidate` marks the browse **list** stale but skips its active refetch
   *     (`refetchType: 'none'`) — the reorder (and any add/remove) lands on the next navigation.
   *   - `invalidate` marks the **summary** stale the same way, so the header's count/completion
   *     (fed by the list total) and its value/copies labels (fed by the summary) stay coherent
   *     with the frozen tiles instead of the summary updating alone (F2 — header mismatch).
   *   - `useListQuery` sets `refetchOnWindowFocus: false` on the list query, so refocusing the
   *     tab won't refetch-and-resort the stale list while the popover is open either (F3).
   * Everything refetches on remount, so navigating away and back settles the true order/counts.
   * Interplay with the heart's overlay source (`CollectionGrid.wishlistSeed`): because the list
   * is frozen, the heart reads the `wishlist-counts` overlay, falling back per-card to the
   * entry's own wanted counts only until the overlay settles so it never blanks on a cold
   * load/page — once settled, an absent card is trusted as unwanted so a quick-remove clears it.
   * The collection twin leaves this off: its grid's count chips read each entry's own list
   * counts, so its list + summary must refetch on a write to update them. It gets the narrower
   * guarantee instead — `composables/holdingListFreeze.ts` holds every grid-shaped refetch
   * (both surfaces') back only *while* a quick-add popover is open and replays it on close, so
   * no grid reflows under an anchored panel even where the order can't stay frozen for a visit. */
  deferListRefetch: boolean
}

/**
 * `placeholderData` for a collection value read whose query key is `[...scope, bulkMaxCents]`:
 * keep showing the previous answer while a key change that moved **only** the bulk threshold
 * refetches, so the landing's stats (and the in-place threshold popover living inside them)
 * stay mounted instead of blanking to a pending state for a beat. Any other key change — a
 * different game, set or include-related scope — gets no placeholder, so one scope's figures
 * never stand in for another's. `scope` returns the key's current values minus the threshold.
 * The placeholder's `isSuccess` is true; only the bulk figures can differ from it (the
 * counts and total value don't depend on the threshold), which is what makes reading it
 * through `isSuccess` gates (the landing's `hasStats`, the browse header) safe.
 *
 * It returns a `computed` that builds a **fresh function per scope value** (vue-query unwraps
 * a ref option before handing it to query-core). The identity change is load-bearing: while a
 * placeholder is already showing, query-core (`QueryObserver.createResult`) reuses it as-is
 * without calling `placeholderData` again as long as the option is the *same function* — so
 * with one stable callback, "threshold change (placeholder up) → game/set change before that
 * refetch lands" would keep the old scope's figures on screen. A new scope means a new
 * function, which query-core does re-ask, and this one then declines.
 */
export function keepAcrossBulkThresholdChange<T>(scope: () => readonly unknown[]) {
  return computed(() => {
    const now = scope()
    return (previous: T | undefined, previousQuery?: { queryKey: readonly unknown[] }) => {
      if (previous === undefined || !previousQuery) return undefined
      const prevKey = previousQuery.queryKey
      const sameScope =
        prevKey.length === now.length + 1 && now.every((part, i) => Object.is(part, prevKey[i]))
      return sameScope ? previous : undefined
    }
  })
}

/**
 * Held counts for the items currently being browsed, keyed by external id (only held
 * items are present) — the data behind the count badges overlaid on the public browse
 * grids (issue #85). Disabled while signed out (badges are a signed-in feature) and when
 * there are no items to look up; the query key carries the id set so a new page refetches
 * while an identical set dedupes. Returns an empty map while signed out so badges clear
 * immediately on logout regardless of any lingering cache. Generic over anything with an
 * `id` (cards or sealed products): the card factory delegates its `useCounts` here, and
 * the wish list's sealed-product counts hook calls it directly.
 *
 * `ready` reports whether the map actually reflects the *current* items: it's true when
 * signed out or there's nothing to look up (a `{}` map is authoritative then), or once
 * the query has settled a non-placeholder result for this id set. The show-ghosts view
 * (issue #112) gates its dimming on it so held cards don't flash as ghosts in the window
 * before their counts load (an empty map would otherwise read as "everything unheld").
 */
export function useBatchCounts(
  countsKey: string,
  getCounts: (token: string, game: string, ids: string[]) => Promise<OwnedCountsMap>,
  game: Ref<string>,
  items: Ref<{ id: string }[]>,
  opts: { enabled?: Ref<boolean>; staleTime?: number } = {},
) {
  const auth = useAuthStore()
  const cardIds = computed(() => items.value.map((item) => item.id))
  // A stable, order-independent key: two renders of the same page hit the same cache.
  const idsKey = computed(() => [...cardIds.value].sort().join(','))
  const options = {
    queryKey: [countsKey, game, idsKey],
    queryFn: (token: string) => getCounts(token, game.value, cardIds.value),
    enabled: computed(() => cardIds.value.length > 0 && (opts.enabled?.value ?? true)),
    // Keep the previous page's badges up while the next page's counts load.
    placeholderData: keepPreviousData,
    // A caller can force a fresh authoritative fetch (e.g. the quick-add dialog seeds
    // absolute-count editors from this, so it wants `0` to re-read on each open). Only
    // set the key when asked: a bare `staleTime: undefined` would override the client's
    // 5-minute default down to 0, refetching the badge queries far more than needed.
    ...(opts.staleTime !== undefined ? { staleTime: opts.staleTime } : {}),
  }
  const query = useAuthedQuery<OwnedCountsMap>(options)
  const ownership = computed<OwnedCountsMap>(() =>
    auth.isAuthenticated ? (query.data.value ?? {}) : {},
  )
  const ready = computed(
    () =>
      !auth.isAuthenticated ||
      cardIds.value.length === 0 ||
      (query.isSuccess.value && !query.isPlaceholderData.value),
  )
  // A fetch in flight. A caller seeding *absolute-count* editors must gate on
  // `ready && !fetching`, not `ready` alone: on a same-key refetch (e.g. the quick-add
  // dialog reopening the same name with `staleTime: 0`) `ready` stays true off the
  // retained cache while the fresh data loads, so `ready` by itself would let an edit
  // save off a stale seed (mirrors OwnedCountControl's `isSuccess && !isFetching`).
  const fetching = computed(() => query.isFetching.value)
  return { ownership, ready, fetching }
}

/**
 * Build the shared holding query composables for one holding table (collection or wish
 * list). Reads go through `useAuthed*` (which routes via the auth store's `authFetch`,
 * refreshing an expired access token transparently); writes invalidate the dependent
 * reads so the list, summary, and per-card controls stay in sync after an edit.
 */
export function makeHoldingQueries(cfg: HoldingQueriesConfig) {
  const { prefix } = cfg

  /**
   * Refresh every view that depends on the holding's contents after a write — a per-card
   * edit or (for a collection) a completed import/sync. Covers the grid, the summary
   * header, the per-card count steppers, the by-drop view, the per-set landing tiles, and
   * the browse-grid count badges. Pass `entryId` to scope the per-card entry invalidation
   * to the edited card; an import touches many cards, so it invalidates the whole game.
   * Pass `seededBinderId` from a binder write that added to the collection: that binder's
   * detail was just seeded from the write's answer, so it is left out of the binder
   * invalidation (no redundant GET that could land over a later write's seed).
   */
  function invalidate(
    qc: QueryClient,
    game: string,
    opts?: { entryId?: string; seededBinderId?: number },
  ) {
    // A grid-shaped key: refetching it re-lays-out (and, for the recency-sorted list, resorts)
    // the tiles. Two things hold one of those back.
    //   - The wish list marks its browse list AND summary stale but skips their active refetch
    //     (see `deferListRefetch`) so a per-card count edit neither resorts the recency-sorted
    //     tiles under an open quick-add popover nor updates the summary-fed header out from
    //     under the frozen list total (keeping count/completion coherent with value/copies).
    //     The collection refetches both to update its list-sourced count chips and its stats.
    //   - EITHER surface holds every grid-shaped key back while a quick-add popover is open
    //     (`holdingListFreeze`) and replays it on close: a grid that reflows under an anchored
    //     popover drags the panel out from under the finger already reaching for it, so the
    //     "Regular +" tap lands on "Foil +" one row below. `frozen` is the narrower, temporary
    //     twin of `deferListRefetch` — the collection can't freeze its order for a whole visit
    //     (its chips come from the list) but it must not reflow *right now*.
    const frozen = isHoldingListFrozen()
    const skipRefetch = { refetchType: 'none' as const }
    /** Invalidate a key whose refetch would reflow the grid. `deferred` marks the wish list's
     * hold-until-navigation pair, which is never replayed on popover close (that would defeat
     * `deferListRefetch`); everything else held only by the freeze is. */
    const reflowing = (queryKey: unknown[], deferred = false) => {
      const hold = deferred || frozen
      qc.invalidateQueries({ queryKey, ...(hold ? skipRefetch : {}) })
      if (frozen && !deferred) deferHoldingRefetch(queryKey)
    }
    reflowing([prefix, game], cfg.deferListRefetch)
    reflowing([`${prefix}-summary`, game], cfg.deferListRefetch)
    // The breakdown panel is a summary-shaped block (bars + a top list), not a grid: it
    // never reflows tiles, so it refetches on every write for both surfaces.
    qc.invalidateQueries({ queryKey: [`${prefix}-breakdown`, game] })
    if (cfg.invalidateCollectionAnalytics) {
      qc.invalidateQueries({ queryKey: ['collection-value-history', game] })
      qc.invalidateQueries({ queryKey: ['collection-value-change', game] })
      qc.invalidateQueries({ queryKey: ['collection-movers', game] })
      qc.invalidateQueries({ queryKey: ['collection-rotation', game] })
      qc.invalidateQueries({ queryKey: ['deck-suggestions', game] })
      // …and the decks' shared-cards read (issue #762), which compares the decks' demand
      // with the copies held: one more copy bought can settle a contention.
      qc.invalidateQueries({ queryKey: ['deck-shared', game] })
      // …and "what can I build" (issue #762) — the precon ranking and a precon's missing
      // cards, both measured against the collection. Imports and adding a deck or precon to
      // the collection come through here too, which is what refreshes the precon page's
      // "to finish" panel after its own "Add to collection".
      qc.invalidateQueries({ queryKey: [BUILDABLE_KEY, game] })
      // …and the binders: a linked binder's "not in collection" flags and its gap-fill dry run
      // (`fill_copy`, "Fill N gaps") are judged against the collection, and the card modal
      // lets the collection be edited with a binder page still open. An import's dry run
      // ("would add N to your collection") moves with it too. Literal keys, mirroring
      // `binderQueries.ts` — importing it here would be a cycle (it imports useCollection).
      // The binder a write just seeded (`seededBinderId`) is already current: skipped.
      const seeded = opts?.seededBinderId
      qc.invalidateQueries({
        queryKey: ['binder', game],
        predicate: (query) => seeded == null || query.queryKey[2] !== seeded,
      })
      qc.invalidateQueries({ queryKey: ['binder-import-preview', game] })
    }
    // The per-card entry and the batch counts repaint tiles IN PLACE (order-independent), so
    // they're never frozen — they're what keeps an open control's own numbers honest.
    qc.invalidateQueries({
      queryKey: opts?.entryId ? [`${prefix}-entry`, game, opts.entryId] : [`${prefix}-entry`, game],
    })
    reflowing([`${prefix}-drops`, game])
    reflowing([`${prefix}-sets`, game])
    qc.invalidateQueries({ queryKey: [cfg.countsKey, game] })
  }

  /** A page of the user's held cards for a game. `page`, `query` and `sort` are reactive:
   * `query` is a Scryfall-style search (same syntax as the catalog) and `sort` is a
   * `field:dir` value (see `lib/cardSort`), all carried in the query key so a change
   * refetches. An optional `set` ref scopes the list to one set, ANDed with the search.
   * `useAuthedQuery` disables it while signed out. */
  function useListQuery(
    game: Ref<string>,
    page: Ref<number>,
    query: Ref<string>,
    sort: Ref<string>,
    set?: Ref<string | undefined>,
    opts: {
      includeRelated?: Ref<boolean>
      enabled?: Ref<boolean>
      copies?: Ref<CopiesFilter>
      leavingStandard?: Ref<boolean>
    } = {},
  ) {
    // Fall back to stable "no scope" / "not grouped" / "unfiltered" refs so the query key is
    // well-formed either way.
    const setCode = set ?? ref<string | undefined>(undefined)
    const includeRelated = opts.includeRelated ?? ref(false)
    const copies = opts.copies ?? ref<CopiesFilter>(EMPTY_COPIES_FILTER)
    const leaving = opts.leavingStandard ?? ref(false)
    const options = {
      // The copies and leaving filters ride the key as REFS (not `.value`), like every other reactive
      // param here, so flipping one refetches.
      queryKey: [prefix, game, setCode, query, sort, page, includeRelated, copies, leaving],
      queryFn: (token: string) =>
        cfg.getList(token, game.value, {
          page: page.value,
          // The catalog grids' page size, so the holding grid matches them.
          pageSize: CARD_PAGE_SIZE,
          q: query.value || undefined,
          set: setCode.value || undefined,
          includeRelated: includeRelated.value || undefined,
          ...toSortParam(sort.value, COLLECTION_DEFAULT_SORT),
          ...copiesFilterParams(copies.value),
          leavingStandard: leaving.value || undefined,
        }),
      // Keep the current grid visible while the next page loads (smoother paging).
      placeholderData: keepPreviousData,
      // Off when a caller opts out — the show-ghosts view fetches the full catalog instead,
      // and the by-drop view fetches drops, so the held-only flat query stays idle in both
      // (no throwaway fetch a drop-set/ghost link would discard).
      enabled: opts.enabled,
      // The wish list freezes its tile order until navigation (see `deferListRefetch`): stop a
      // window-focus refetch from resorting the stale recency-sorted list under an open quick-add
      // popover. Scoped to this list query only — mounts/navigation still refetch. The collection
      // keeps refetching on refocus (its list-sourced chips need it), but not *while* a quick-add
      // popover is open: coming back to the tab is the most common way the grid used to resort
      // under an open panel, and it's exactly when the user is reaching for a stepper. Deferred,
      // not dropped — `useHoldingListFreeze` replays it when the popover closes.
      ...(cfg.deferListRefetch
        ? { refetchOnWindowFocus: false as const, refetchOnReconnect: refetchUnlessFrozen }
        : { refetchOnWindowFocus: refetchUnlessFrozen, refetchOnReconnect: refetchUnlessFrozen }),
    }
    return useAuthedQuery<CollectionPage>(options)
  }

  /** A page (by drop) of the signed-in user's held cards in a drop-grouped set (e.g.
   * Secret Lair), grouped by Secret Lair drop — the holding mirror of the catalog's
   * by-drop view. `code` is the set; `page`/`query` are reactive (carried in the key). The
   * caller gates it on the by-drop view being active (and auth) via `opts.enabled`. */
  function useDropsQuery(
    game: Ref<string>,
    code: Ref<string>,
    page: Ref<number>,
    query: Ref<string>,
    opts: {
      enabled?: Ref<boolean>
      copies?: Ref<CopiesFilter>
      leavingStandard?: Ref<boolean>
    } = {},
  ) {
    const copies = opts.copies ?? ref<CopiesFilter>(EMPTY_COPIES_FILTER)
    const leaving = opts.leavingStandard ?? ref(false)
    const options = {
      queryKey: [`${prefix}-drops`, game, code, query, page, copies, leaving],
      queryFn: (token: string) =>
        cfg.getSetDrops(token, game.value, code.value, {
          page: page.value,
          pageSize: DROP_PAGE_SIZE,
          q: query.value || undefined,
          ...copiesFilterParams(copies.value),
          leavingStandard: leaving.value || undefined,
        }),
      placeholderData: keepPreviousData,
      enabled: opts.enabled,
      refetchOnWindowFocus: refetchUnlessFrozen,
      refetchOnReconnect: refetchUnlessFrozen,
    }
    return useAuthedQuery<CollectionDropGroupPage>(options)
  }

  /** A page (by sub-type) of the signed-in user's held cards in a set, grouped by card
   * treatment. Gated on the by-treatment view via `opts.enabled`; `query` narrows the held
   * cards within each sub-type. */
  function useSubtypesQuery(
    game: Ref<string>,
    code: Ref<string>,
    page: Ref<number>,
    query: Ref<string>,
    opts: {
      enabled?: Ref<boolean>
      copies?: Ref<CopiesFilter>
      leavingStandard?: Ref<boolean>
    } = {},
  ) {
    const copies = opts.copies ?? ref<CopiesFilter>(EMPTY_COPIES_FILTER)
    const leaving = opts.leavingStandard ?? ref(false)
    const options = {
      queryKey: [`${prefix}-subtypes`, game, code, query, page, copies, leaving],
      queryFn: (token: string) =>
        cfg.getSetSubtypes(token, game.value, code.value, {
          page: page.value,
          pageSize: SUBTYPE_PAGE_SIZE,
          q: query.value || undefined,
          ...copiesFilterParams(copies.value),
          leavingStandard: leaving.value || undefined,
        }),
      placeholderData: keepPreviousData,
      enabled: opts.enabled,
      refetchOnWindowFocus: refetchUnlessFrozen,
      refetchOnReconnect: refetchUnlessFrozen,
    }
    return useAuthedQuery<CollectionSubtypeGroupPage>(options)
  }

  /** Aggregate stats (unique cards, total copies, estimated value) for the holding,
   * optionally scoped to one set — and, with `includeRelated`, that set's whole group (so
   * the value matches the include-related browse view). */
  function useSummaryQuery(
    game: Ref<string>,
    set?: Ref<string | undefined>,
    opts: { enabled?: Ref<boolean>; includeRelated?: Ref<boolean> } = {},
  ) {
    const setCode = set ?? ref<string | undefined>(undefined)
    const includeRelated = opts.includeRelated ?? ref(false)
    if (cfg.withBulkThreshold) {
      // The user's bulk-threshold preference decides the cutoff the server splits the bulk
      // value at. It's in the query key (as a computed ref) so changing it (in Settings or the
      // landing's in-place cog) refetches the summary — keeping the previous figures up
      // meanwhile (`keepAcrossBulkThresholdChange`); the store default matches the server's,
      // so a signed-out / never-changed user gets the standard $1 split.
      const bulkThreshold = useBulkThresholdStore()
      const bulkMaxCents = computed(() => bulkThreshold.cents)
      const options = {
        queryKey: [`${prefix}-summary`, game, setCode, includeRelated, bulkMaxCents],
        queryFn: (token: string) =>
          cfg.getSummary(
            token,
            game.value,
            setCode.value || undefined,
            includeRelated.value,
            bulkMaxCents.value,
          ),
        enabled: opts.enabled,
        refetchOnWindowFocus: refetchUnlessFrozen,
        refetchOnReconnect: refetchUnlessFrozen,
        placeholderData: keepAcrossBulkThresholdChange<CollectionSummary>(() => [
          `${prefix}-summary`,
          game.value,
          setCode.value,
          includeRelated.value,
        ]),
      }
      return useAuthedQuery<CollectionSummary>(options)
    }
    const options = {
      queryKey: [`${prefix}-summary`, game, setCode, includeRelated],
      queryFn: (token: string) =>
        cfg.getSummary(token, game.value, setCode.value || undefined, includeRelated.value),
      enabled: opts.enabled,
      refetchOnWindowFocus: refetchUnlessFrozen,
      refetchOnReconnect: refetchUnlessFrozen,
    }
    return useAuthedQuery<CollectionSummary>(options)
  }

  /** The sets the signed-in user holds cards in (newest set first) — the per-set landing.
   * For a collection, carries the bulk-threshold preference so each tile's bulk slice
   * matches the summary header (and refetches when the threshold changes). */
  function useSetsQuery(game: Ref<string>) {
    if (cfg.withBulkThreshold) {
      const bulkThreshold = useBulkThresholdStore()
      const bulkMaxCents = computed(() => bulkThreshold.cents)
      const options = {
        queryKey: [`${prefix}-sets`, game, bulkMaxCents],
        queryFn: (token: string) => cfg.getSets(token, game.value, bulkMaxCents.value),
        refetchOnWindowFocus: refetchUnlessFrozen,
        refetchOnReconnect: refetchUnlessFrozen,
        placeholderData: keepAcrossBulkThresholdChange<{ data: CollectionSet[] }>(() => [
          `${prefix}-sets`,
          game.value,
        ]),
      }
      return useAuthedQuery<{ data: CollectionSet[] }>(options)
    }
    const options = {
      queryKey: [`${prefix}-sets`, game],
      queryFn: (token: string) => cfg.getSets(token, game.value),
      refetchOnWindowFocus: refetchUnlessFrozen,
      refetchOnReconnect: refetchUnlessFrozen,
    }
    return useAuthedQuery<{ data: CollectionSet[] }>(options)
  }

  /** Where the holding's value sits (issue #680): copies + value by rarity, colour, card
   * type and finish, plus the top holdings by held value — the landing's breakdown panel.
   * For a collection, carries the bulk-threshold preference so the embedded summary's bulk
   * slice matches the header (and refetches when the threshold changes). `enabled` lets the
   * landing hold the (whole-holdings) scan back until something is held. */
  function useBreakdownQuery(game: Ref<string>, opts: { enabled?: Ref<boolean> } = {}) {
    if (cfg.withBulkThreshold) {
      const bulkThreshold = useBulkThresholdStore()
      const bulkMaxCents = computed(() => bulkThreshold.cents)
      const options = {
        queryKey: [`${prefix}-breakdown`, game, bulkMaxCents],
        queryFn: (token: string) => cfg.getBreakdown(token, game.value, bulkMaxCents.value),
        enabled: opts.enabled,
        placeholderData: keepAcrossBulkThresholdChange<HoldingBreakdown>(() => [
          `${prefix}-breakdown`,
          game.value,
        ]),
      }
      return useAuthedQuery<HoldingBreakdown>(options)
    }
    const options = {
      queryKey: [`${prefix}-breakdown`, game],
      queryFn: (token: string) => cfg.getBreakdown(token, game.value),
      enabled: opts.enabled,
    }
    return useAuthedQuery<HoldingBreakdown>(options)
  }

  /**
   * How many copies of one card the signed-in user holds — for the card-detail controls.
   * Options let a caller defer and refresh the fetch: `enabled` gates it (e.g. the grid
   * quick-add control only wants the authoritative holding once its popover opens, not for
   * every visible tile), and `staleTime` (e.g. `0`) forces a re-fetch each time the query
   * re-enables so the control never seeds an absolute-count edit off a stale cached holding.
   */
  function useEntryQuery(
    game: Ref<string>,
    id: Ref<string>,
    opts: { enabled?: Ref<boolean>; staleTime?: number } = {},
  ) {
    const options = {
      queryKey: [`${prefix}-entry`, game, id],
      queryFn: (token: string) => cfg.getEntry(token, game.value, id.value),
      enabled: opts.enabled,
      staleTime: opts.staleTime,
    }
    return useAuthedQuery<CollectionQuantities>(options)
  }

  /** Held counts for the cards currently being browsed — the browse-grid count badges
   * (issue #85). Delegates to the standalone `useBatchCounts`, threading this factory's
   * counts key + api function; see that hook for the ready/fetching seed-gate semantics. */
  function useCounts(
    game: Ref<string>,
    cards: Ref<Card[]>,
    opts: { enabled?: Ref<boolean>; staleTime?: number } = {},
  ) {
    return useBatchCounts(cfg.countsKey, cfg.getCounts, game, cards, opts)
  }

  /**
   * Set the held counts for a card. On success the per-card cache is updated immediately;
   * on settle the list + summary (+ that card's entry) are invalidated so every dependent
   * view refreshes.
   */
  function useSetEntryMutation() {
    const qc = useQueryClient()
    const options = {
      mutationFn: (token: string, vars: SetHoldingVars) =>
        cfg.setEntry(token, vars.game, vars.id, {
          quantity: vars.quantity,
          foil_quantity: vars.foil_quantity,
        }),
      onSuccess: (data: CollectionQuantities, vars: SetHoldingVars) => {
        qc.setQueryData([`${prefix}-entry`, vars.game, vars.id], data)
      },
      onSettled: (
        _data: CollectionQuantities | undefined,
        _error: ApiError | null,
        vars: SetHoldingVars,
      ) => {
        invalidate(qc, vars.game, { entryId: vars.id })
      },
    }
    return useAuthedMutation<CollectionQuantities, SetHoldingVars>(options)
  }

  return {
    invalidate,
    useListQuery,
    useDropsQuery,
    useSubtypesQuery,
    useSummaryQuery,
    useSetsQuery,
    useBreakdownQuery,
    useEntryQuery,
    useCounts,
    useSetEntryMutation,
  }
}
