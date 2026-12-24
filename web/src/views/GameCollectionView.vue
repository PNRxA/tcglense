<script setup lang="ts">
import { computed, ref } from 'vue'
import { ArrowRight } from '@lucide/vue'
import { RouterLink } from 'vue-router'
import PageBreadcrumbs from '@/components/PageBreadcrumbs.vue'
import PriceChart from '@/components/cards/PriceChart.vue'
import CollectionImportControls from '@/components/collection/CollectionImportControls.vue'
import CollectionMovers from '@/components/collection/CollectionMovers.vue'
import CollectionSettingsMenu from '@/components/collection/CollectionSettingsMenu.vue'
import CollectionSignInPrompt from '@/components/collection/CollectionSignInPrompt.vue'
import HoldingQuickAdd from '@/components/holdings/HoldingQuickAdd.vue'
import HoldingScanLink from '@/components/holdings/HoldingScanLink.vue'
import HoldingsHeader from '@/components/holdings/HoldingsHeader.vue'
import HoldingsLanding from '@/components/holdings/HoldingsLanding.vue'
import { useGameName } from '@/composables/useCatalog'
import {
  useCollectionBreakdownQuery,
  useCollectionProductSummaryQuery,
  useCollectionSetsQuery,
  useCollectionSummaryQuery,
  useCollectionValueChangeQuery,
} from '@/composables/useCollection'
import { useCollectionVisibilityQuery } from '@/composables/useCollectionVisibility'
import { useHoldingsLanding } from '@/composables/useHoldingsLanding'
import { getCollectionValueHistory } from '@/lib/api'
import { persistedRef } from '@/lib/persistedRef'
import { preconsPath } from '@/lib/precons'
import { usePageMeta } from '@/lib/seo'
import { DEFAULT_CHANGE_WINDOW, isChangeWindow } from '@/lib/valueChange'
import { useAuthStore } from '@/stores/auth'
import type { MoverWindow, PriceRange } from '@/lib/api'

// The per-game collection landing. The page itself (value card, leading sets, breakdown, the
// cards/sealed holdings) is the shared HoldingsLanding over `useHoldingsLanding`, the wish list's
// too; this view adds what only a collection has: import/export, the value change and history,
// the movers, and the "what can I build" link. The card grids live on CollectionBrowseView
// (`/collection/:game/cards` + `.../sets/:code`).
const props = defineProps<{ game: string }>()

const landing = useHoldingsLanding(props, {
  useSummaryQuery: useCollectionSummaryQuery,
  useProductSummaryQuery: useCollectionProductSummaryQuery,
  useHeldSetsQuery: useCollectionSetsQuery,
  useBreakdownQuery: useCollectionBreakdownQuery,
  list: 'collection',
  basePath: '/collection',
  withBulk: true,
})
const { game: gameId, hasStats, hasAnyHoldings } = landing

const gameName = useGameName(gameId)
const auth = useAuthStore()

// The movement under each total: how much the current basket moved over the picked window, per
// holding kind and rolled up. One shared window drives every line (they are one request), any
// line's window tag moves them all, and the choice persists per device. Gated on something being
// held, so an empty collection never pays for it; a line self-hides until a capture reaches back
// to the window's baseline. The change rides the snapshot-day figures while the totals beside it
// are the live summary, so on a day the capture lags the live prices the two can differ by that
// lag; the line says which capture it is measured to.
const changeWindow = persistedRef<MoverWindow>(
  'tcglense_collection_change_window',
  DEFAULT_CHANGE_WINDOW,
  isChangeWindow,
)
const valueChangeQuery = useCollectionValueChangeQuery(gameId, changeWindow, {
  enabled: hasAnyHoldings,
})
const valueChange = computed(() => valueChangeQuery.data.value)

// The value chart / movers panel show per the server-backed display prefs, toggled from the
// settings menu (issue #381). While the prefs load (or with no row yet) both default to shown, so
// a transient prefs-query miss never hides them.
const visibility = useCollectionVisibilityQuery(gameId)
const showValueChart = computed(() => visibility.data.value?.show_value_chart ?? true)
const showMovers = computed(() => visibility.data.value?.show_movers ?? true)
const moversExpanded = ref(false)
// Whether the value chart is open, remembered per device. It starts open where it sits beside the
// set progress (xl), and closed below that, where it would push the holdings down the page. Closed,
// the history (a rate-limited analytics read) is never fetched.
const chartFitsBeside = window.matchMedia?.('(min-width: 80rem)').matches ?? false
const chartOpen = persistedRef<'open' | 'closed'>(
  'tcglense_collection_value_chart',
  chartFitsBeside ? 'open' : 'closed',
  (value): value is 'open' | 'closed' => value === 'open' || value === 'closed',
)

// Per-account page — kept out of search indexes.
usePageMeta({
  title: () => `Your ${gameName.value} collection`,
  canonicalPath: () => `/collection/${gameId.value}`,
  noindex: true,
})

// Value-over-time chart fetcher. PriceChart owns its own query (it appends the selected
// range to the base key); the read goes through the auth store so an expired access token
// refreshes transparently — the endpoint is per-user and authenticated.
function fetchValueHistory(range: PriceRange) {
  return auth.authFetch((token) => getCollectionValueHistory(token, gameId.value, range))
}
</script>

<template>
  <div class="mx-auto max-w-page px-4 pt-6 pb-10">
    <PageBreadcrumbs :items="[{ label: 'Collection', to: '/collection' }, { label: gameName }]" />

    <!-- Signed out (session resolved): the collection routes are public, so rather than
         bouncing to the login page we prompt to sign in / sign up right here. While the
         initial session is still resolving, the landing's own loading state stands in, so a
         signed-in returning visitor never flashes the sign-in prompt. -->
    <CollectionSignInPrompt
      v-if="auth.sessionResolved && !auth.isAuthenticated"
      :game-name="gameName"
    />

    <template v-else>
      <HoldingsHeader :title="`Your ${gameName} collection`">
        <template #actions>
          <template v-if="auth.isAuthenticated">
            <HoldingQuickAdd :game="game" list="collection" class="flex-1 xl:w-72 xl:flex-none" />
            <HoldingScanLink list="collection" />
            <CollectionImportControls :game="game" />
            <CollectionSettingsMenu :game="game" />
          </template>
        </template>
      </HoldingsHeader>

      <HoldingsLanding
        v-model:change-window="changeWindow"
        :chart-open="showValueChart && chartOpen === 'open'"
        :landing="landing"
        :value-change="valueChange"
        :value-change-pending="valueChangeQuery.isPending.value"
        @update:chart-open="chartOpen = $event ? 'open' : 'closed'"
      >
        <!-- Cards and sealed products as two lines, each toggleable via the legend. -->
        <template v-if="showValueChart" #chart>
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
        </template>
        <template #panels>
          <CollectionMovers
            v-if="showMovers"
            v-model:expanded="moversExpanded"
            :game="game"
            class="min-w-0"
            :class="moversExpanded ? 'md:basis-full' : 'md:flex-1 md:basis-48'"
          />
          <!-- "What can I build" is the precon browse ranked against this collection. -->
          <RouterLink
            v-if="hasStats"
            :to="{ path: preconsPath(game), query: { sort: 'share' } }"
            class="bg-card hover:bg-muted/40 focus-visible:ring-ring/50 flex min-w-0 items-center gap-3 rounded-xl border px-4 py-3 shadow-sm transition-colors outline-none focus-visible:ring-3 md:flex-1 md:basis-48"
          >
            <span class="min-w-0 flex-1">
              <span class="font-heading block text-sm font-semibold">What can I build?</span>
              <span class="text-muted-foreground mt-0.5 block text-xs">
                Preconstructed decks, ranked by how much of each you own.
              </span>
            </span>
            <ArrowRight class="text-muted-foreground size-4 shrink-0" aria-hidden="true" />
          </RouterLink>
        </template>
      </HoldingsLanding>
    </template>
  </div>
</template>
