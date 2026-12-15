<script setup lang="ts">
import { BookOpen, LayoutGrid, ScanLine } from '@lucide/vue'
import { computed } from 'vue'
import { RouterLink } from 'vue-router'
import PageBreadcrumbs from '@/components/PageBreadcrumbs.vue'
import { buttonVariants } from '@/components/ui/button'
import CardSearchBox from '@/components/cards/CardSearchBox.vue'
import PriceChart from '@/components/cards/PriceChart.vue'
import SetGridSkeleton from '@/components/cards/SetGridSkeleton.vue'
import SetGroupGrid from '@/components/cards/SetGroupGrid.vue'
import StickySearchBar from '@/components/cards/StickySearchBar.vue'
import BulkThresholdPopover from '@/components/collection/BulkThresholdPopover.vue'
import CollectionMovers from '@/components/collection/CollectionMovers.vue'
import CollectionSettingsMenu from '@/components/collection/CollectionSettingsMenu.vue'
import CollectionSignInPrompt from '@/components/collection/CollectionSignInPrompt.vue'
import CollectionImportControls from '@/components/collection/CollectionImportControls.vue'
import QuickAddBox from '@/components/collection/QuickAddBox.vue'
import SetsScopeToggle from '@/components/collection/SetsScopeToggle.vue'
import HoldingBreakdownPanel from '@/components/holdings/HoldingBreakdownPanel.vue'
import ProductHoldingSection from '@/components/products/ProductHoldingSection.vue'
import CollapsibleSection from '@/components/shared/CollapsibleSection.vue'
import HoldingStatList from '@/components/shared/HoldingStatList.vue'
import { useGameName } from '@/composables/useCatalog'
import {
  useCollectionBreakdownQuery,
  useCollectionProductSummaryQuery,
  useCollectionSetsQuery,
  useCollectionSummaryQuery,
  useCollectionValueChangeQuery,
} from '@/composables/useCollection'
import { useCollectionVisibilityQuery } from '@/composables/useCollectionVisibility'
import { useCurrency } from '@/composables/useCurrency'
import { useHoldingsLanding } from '@/composables/useHoldingsLanding'
import { getCollectionValueHistory } from '@/lib/api'
import { sumUsd } from '@/lib/money'
import { persistedRef } from '@/lib/persistedRef'
import { usePageMeta } from '@/lib/seo'
import { DEFAULT_CHANGE_WINDOW, describeValueChange, isChangeWindow } from '@/lib/valueChange'
import { useAuthStore } from '@/stores/auth'
import type { MoverWindow, PriceRange } from '@/lib/api'

// The per-game collection landing: pick a set to see just your cards from it, or "All
// cards" for the whole collection. By default it lists just the sets you own cards in;
// a segmented toggle (`?sets=all`) flips it to the catalog game view's FULL set list —
// featured + year sections and all — the same Collected/All-sets control as the
// wish-list landing. Either way the per-set owned counts/values overlay the tiles that
// have any. The shared landing pipeline (scope toggle, filter + grouping, sectioning,
// ownership map, header stats) lives in `useHoldingsLanding`; this view layers on the
// collection-only extras (import/export controls, camera scan, value-history chart, bulk-value
// stat, the daily value change under each total). The actual card grids live on
// CollectionBrowseView (`/collection/:game/cards` + `.../sets/:code`).
const props = defineProps<{ game: string }>()
const money = useCurrency()

const {
  game,
  summary,
  heldSets: ownedSets,
  showAllSets,
  setShowAllSets,
  catalogSets,
  sourceSets,
  filter,
  trimmedFilter,
  filtering,
  groups,
  relatedCount,
  activePending,
  activeError,
  sections,
  ownership,
  totalValue,
  bulkValue,
  hasStats,
  breakdown,
  breakdownPending,
  breakdownError,
  breakdownExpanded,
} = useHoldingsLanding(props, {
  useSummaryQuery: useCollectionSummaryQuery,
  useHeldSetsQuery: useCollectionSetsQuery,
  useBreakdownQuery: useCollectionBreakdownQuery,
  basePath: '/collection',
  withBulk: true,
})

const gameName = useGameName(game)
const auth = useAuthStore()
const productSummaryQuery = useCollectionProductSummaryQuery(game)
const productSummary = computed(() => productSummaryQuery.data.value)
const hasProductStats = computed(() => (productSummary.value?.unique_products ?? 0) > 0)

// The movement under each total (the combined overview's, the cards section's and the sealed
// section's): how much the current basket moved over the picked window, per holding kind and
// rolled up. One shared window drives all three lines (they are one request) — each line's
// window tag opens the picker, and a pick on any of them moves them all — fetched per window
// and cached so switching back is instant; the choice persists per device (a display
// preference, like the theme and card size) and opens on a week. Gated on something being held so an
// empty collection never pays for it; each line self-hides until a capture reaches back to
// the window's baseline. The change rides the snapshot-day figures while the totals beside it
// are the live summary, so on a day the capture lags the live prices the two can differ by
// that lag — the line says which capture it is measured to. The combined total is the sum of
// *both* summaries, so its rolled-up delta shows only once both have answered: with one
// summary missing (an error or a retry in flight) the figure above it would be one kind's
// value under both kinds' movement.
const hasAnyHoldings = computed(() => hasStats.value || hasProductStats.value)
const changeWindow = persistedRef<MoverWindow>(
  'tcglense_collection_change_window',
  DEFAULT_CHANGE_WINDOW,
  isChangeWindow,
)
const valueChangeQuery = useCollectionValueChangeQuery(game, changeWindow, {
  enabled: hasAnyHoldings,
})
const valueChange = computed(() => valueChangeQuery.data.value)
const totalChange = computed(() =>
  summary.value && productSummary.value
    ? describeValueChange(valueChange.value?.total, money.formatUsd, changeWindow.value)
    : null,
)
const cardsChange = computed(() =>
  describeValueChange(valueChange.value?.cards, money.formatUsd, changeWindow.value),
)

// The stat both rows key their "Bulk value" on, so the template can hang the in-place
// threshold cog (BulkThresholdPopover) beside that one label.
const BULK_STAT_KEY = 'bulk-value'

// Top-of-page combined overview (cards + sealed rolled together), the headline above the
// per-section breakdowns; empty (so it self-hides) until at least one holding exists.
const combinedStats = computed(() => {
  if (!hasAnyHoldings.value) return []
  const cards = summary.value
  const products = productSummary.value
  return [
    {
      label: 'Unique items',
      value: ((cards?.unique_cards ?? 0) + (products?.unique_products ?? 0)).toLocaleString(),
    },
    {
      label: 'Total items',
      value: ((cards?.total_cards ?? 0) + (products?.total_products ?? 0)).toLocaleString(),
    },
    {
      label: 'Total value',
      value: money.formatUsd(sumUsd(cards?.total_value_usd, products?.total_value_usd)),
      change: totalChange.value,
    },
    // Bulk is a cards-only slice: a sealed summary (`ProductHoldingSummary`) carries no bulk
    // split, so the overview's bulk figure is the cards' alone. The server answers
    // `bulk_value_usd: null` while no held card is priced, so a sealed-only collection shows
    // no "$0.00" bulk without a gate here.
    { key: BULK_STAT_KEY, label: 'Bulk value', value: bulkValue.value },
  ]
})

// The cards section's own unique / total / value (+ bulk) stats, under its heading below.
const cardStats = computed(() =>
  hasStats.value
    ? [
        { label: 'Unique cards', value: summary.value?.unique_cards.toLocaleString() ?? null },
        { label: 'Total copies', value: summary.value?.total_cards.toLocaleString() ?? null },
        { label: 'Total value', value: totalValue.value, change: cardsChange.value },
        // The bulk slice of the total (cards under the user's threshold, $1 by default), so
        // it's clear how much of the collection's value is chaff vs. real money.
        { key: BULK_STAT_KEY, label: 'Bulk value', value: bulkValue.value },
      ]
    : [],
)
// The value chart / movers panel show per the server-backed display prefs, toggled from
// the header's settings menu (issue #381). While the prefs load (or with no row yet) both
// default to shown — fail-open, so a transient prefs-query miss never hides these core
// sections. The cost is only that a section a user *has* hidden shows for a beat on a cold
// load before the pref resolves (warm navigations read it from cache, so no flash).
const visibility = useCollectionVisibilityQuery(game)
const showValueChart = computed(() => visibility.data.value?.show_value_chart ?? true)
const showMovers = computed(() => visibility.data.value?.show_movers ?? true)

// Per-account page — kept out of search indexes.
usePageMeta({
  title: () => `Your ${gameName.value} collection`,
  canonicalPath: () => `/collection/${game.value}`,
  noindex: true,
})

// Value-over-time chart fetcher. PriceChart owns its own query (it appends the selected
// range to the base key); the read goes through the auth store so an expired access token
// refreshes transparently — the endpoint is per-user and authenticated.
function fetchValueHistory(range: PriceRange) {
  return auth.authFetch((token) => getCollectionValueHistory(token, game.value, range))
}
</script>

<template>
  <div class="mx-auto max-w-6xl px-4 py-10">
    <PageBreadcrumbs :items="[{ label: 'Collection', to: '/collection' }, { label: gameName }]" />

    <!-- Signed out (session resolved): the collection routes are public, so rather than
         bouncing to the login page we prompt to sign in / sign up right here. While the
         initial session is still resolving, show the pending grid instead so a signed-in
         returning visitor never flashes the sign-in prompt. -->
    <CollectionSignInPrompt
      v-if="auth.sessionResolved && !auth.isAuthenticated"
      :game-name="gameName"
    />

    <template v-else-if="auth.isAuthenticated">
      <header class="mb-6">
        <!-- Title + the settings menu (issue #381): sharing (public/private) and the
             show/hide toggles for the value chart and movers panel live behind the gear,
             pinned top-right so the header stays uncluttered. -->
        <div class="flex items-start justify-between gap-4">
          <div>
            <h1 class="text-3xl font-semibold tracking-tight">Your {{ gameName }} collection</h1>
            <!-- The active mode's set count — just the owned sets by default, the whole
                 catalog under "All sets" — mirroring the catalog game view's header line. -->
            <p class="text-muted-foreground mt-1">
              {{ groups.length }} {{ groups.length === 1 ? 'set' : 'sets' }}
              <template v-if="relatedCount > 0"> · {{ relatedCount }} related</template>
              <template v-if="filtering"> matching “{{ trimmedFilter }}”</template>
            </p>
          </div>
          <CollectionSettingsMenu :game="game" />
        </div>

        <!-- Combined cards + sealed overview; the detailed per-section breakdowns live under
             the sealed and cards headings further down. The total's change line carries the
             window picker (its tag), bound to the one window every line on the page shares. -->
        <HoldingStatList
          v-model:change-window="changeWindow"
          :items="combinedStats"
          size="lg"
          class="mt-4"
        >
          <!-- The threshold cog beside "Bulk value" (here and in the cards row below). -->
          <template #label-action="{ item }">
            <BulkThresholdPopover v-if="item.key === BULK_STAT_KEY" />
          </template>
        </HoldingStatList>

        <div class="mt-5 grid max-w-3xl gap-4 sm:grid-cols-2">
          <div>
            <p class="text-muted-foreground mb-1.5 text-xs font-medium tracking-wide uppercase">
              Quick add a card
            </p>
            <QuickAddBox :game="game" />
            <RouterLink
              to="/scan"
              :class="buttonVariants({ variant: 'outline', size: 'sm' })"
              class="mt-2 inline-flex"
            >
              <ScanLine />
              Scan cards with your camera
            </RouterLink>
          </div>
          <div>
            <p class="text-muted-foreground mb-1.5 text-xs font-medium tracking-wide uppercase">
              Quick add a sealed product
            </p>
            <QuickAddBox :game="game" kind="product" />
          </div>
        </div>

        <CollectionImportControls :game="game" />
      </header>

      <!-- Card and sealed-product value over time — the current basket re-priced from
           historic snapshots, as two independent lines on the shared history chart, each
           toggleable via the legend. Show it when either holding kind exists. It rests
           collapsed (like the two analytics panels below it): the disclosure mounts its body
           only while open, so the frameless chart — and the value-history query it owns —
           exist only once the section is opened. -->
      <CollapsibleSection
        v-if="(hasStats || hasProductStats) && showValueChart"
        title="Collection value"
        blurb="Your cards and sealed products re-priced at each day's captured prices."
        heading="h2"
      >
        <PriceChart
          title="Collection value"
          empty-text="No value history for this range yet."
          :series-labels="{ primary: 'Cards', secondary: 'Sealed products' }"
          :query-key="['collection-value-history', game]"
          :fetcher="fetchValueHistory"
          :game="game"
          toggleable
          frameless
        />
      </CollapsibleSection>

      <!-- One panel switches between independent Singles and Sealed mover rankings. -->
      <CollectionMovers
        v-if="(hasStats || hasProductStats) && showMovers"
        :game="game"
        class="mb-10"
      />

      <!-- Keep the sealed holdings grid directly below the collection analytics. -->
      <ProductHoldingSection
        :game="game"
        list="collection"
        v-model:change-window="changeWindow"
        :value-change="valueChange?.sealed"
        class="mt-8 mb-8"
      />

      <!-- Cards section heading + its own unique / total / value (+ bulk) stats, matching
           the sealed section's heading + stats above. -->
      <h2 class="mb-4 text-lg font-semibold">Cards</h2>
      <HoldingStatList v-model:change-window="changeWindow" :items="cardStats" class="mb-6">
        <template #label-action="{ item }">
          <BulkThresholdPopover v-if="item.key === BULK_STAT_KEY" />
        </template>
      </HoldingStatList>

      <!-- Where the cards' value sits (issue #680): by rarity / colour / type / finish, and
           the top holdings by held value. Beside the stats it slices; gated like them, and
           collapsed by default — the engine gates the query on the bound open state. -->
      <HoldingBreakdownPanel
        v-if="hasStats"
        v-model:expanded="breakdownExpanded"
        :game="game"
        :breakdown="breakdown"
        :pending="breakdownPending"
        :error="breakdownError"
        count-noun="owned"
        class="mb-8"
      />

      <!-- The set list — owned sets by default, the whole catalog under "All sets".
           The filter bar sticks to the top of the viewport, and the all-mode year
           headings below offset against its fixed height (their sticky `top-15`),
           mirroring the catalog game view. -->
      <StickySearchBar class="mb-6 flex flex-wrap items-center gap-3">
        <!-- Which sets to list — the GroupViewToggle-style segmented control. -->
        <SetsScopeToggle
          :model-value="showAllSets"
          collected-label="Collected"
          @update:model-value="setShowAllSets"
        />
        <CardSearchBox
          v-if="sourceSets.length"
          v-model="filter"
          class="w-full sm:w-64"
          aria-label="Filter sets by name or code"
          placeholder="Filter sets…"
        />
        <RouterLink
          :to="`/collection/${game}/cards`"
          :class="buttonVariants({ variant: 'default' })"
          class="shrink-0"
        >
          <LayoutGrid />
          View all cards
        </RouterLink>
        <RouterLink
          :to="`/collection/${game}/binder`"
          :class="buttonVariants({ variant: 'outline' })"
          class="shrink-0"
        >
          <BookOpen />
          Binder
        </RouterLink>
      </StickySearchBar>

      <SetGridSkeleton v-if="activePending" />
      <p v-else-if="activeError" class="text-destructive py-12">
        Couldn't load sets. Please retry.
      </p>
      <p v-else-if="showAllSets && !catalogSets.length" class="text-muted-foreground py-12">
        No sets available yet.
      </p>
      <!-- Collected mode with no card-bearing sets: offer the all-sets view. Sealed
           products, if any, remain visible in their independent section above. -->
      <div v-else-if="!showAllSets && !ownedSets.length" class="py-16 text-center">
        <p class="text-muted-foreground">No sets with collected cards yet.</p>
        <button
          type="button"
          :class="buttonVariants({ variant: 'default' })"
          class="mt-4 inline-flex"
          @click="setShowAllSets(true)"
        >
          <LayoutGrid />
          Show all sets to start adding
        </button>
      </div>
      <p v-else-if="filtering && !groups.length" class="text-muted-foreground py-12">
        No sets match “{{ trimmedFilter }}”.
      </p>

      <!-- All sets: the catalog game view's featured + year sections. -->
      <div v-else-if="showAllSets" class="space-y-10">
        <section v-for="section in sections" :key="section.key">
          <!-- Stuck below the sticky filter bar above (top-15 = its height) so the
               two stack rather than overlap at the top of the viewport. -->
          <div
            class="bg-background/85 sticky top-15 z-10 -mx-4 mb-3 flex items-baseline gap-2 border-b px-4 py-2 backdrop-blur"
          >
            <h2 class="text-xl font-semibold tracking-tight">{{ section.label }}</h2>
            <span class="text-muted-foreground text-sm">
              {{ section.groups.length }} {{ section.groups.length === 1 ? 'set' : 'sets' }}
            </span>
          </div>
          <SetGroupGrid
            :game="game"
            :groups="section.groups"
            :scroll-mt="28"
            base-path="/collection"
            :query="trimmedFilter"
            :ownership="ownership"
          />
        </section>
      </div>

      <!-- Owned sets only (the default): a flat newest-first grid. Owned sub-sets nest
           under their parent (SetGroup), matching the catalog game view; a childless
           owned set stays a plain tile. Both link to the collection's per-set view and
           show owned counts. -->
      <SetGroupGrid
        v-else
        :game="game"
        :groups="groups"
        :scroll-mt="28"
        base-path="/collection"
        :query="trimmedFilter"
        :ownership="ownership"
      />
    </template>

    <!-- Initial session still resolving: reserve the set grid's layout. -->
    <SetGridSkeleton v-else />
  </div>
</template>
