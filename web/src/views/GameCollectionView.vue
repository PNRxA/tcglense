<script setup lang="ts">
import { computed, watch } from 'vue'
import PageBreadcrumbs from '@/components/PageBreadcrumbs.vue'
import PriceChart from '@/components/cards/PriceChart.vue'
import CollectionImportControls from '@/components/collection/CollectionImportControls.vue'
import CollectionRotationBanner from '@/components/collection/CollectionRotationBanner.vue'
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
import { usePageMeta } from '@/lib/seo'
import { DEFAULT_CHANGE_WINDOW, isChangeWindow } from '@/lib/valueChange'
import { useAuthStore } from '@/stores/auth'
import type { MoverWindow, PriceRange } from '@/lib/api'

// The per-game collection landing. The page itself (value card, leading sets, breakdown, the
// cards/sealed holdings) is the shared HoldingsLanding over `useHoldingsLanding`, the wish list's
// too; this view adds what only a collection has: import/export, the Standard rotation banner, the value change and history,
// and the movers and "what can I build?" insights. The card grids live on CollectionBrowseView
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
const { game: gameId, hasAnyHoldings, openInsight } = landing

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

// The value chart and the movers show per the server-backed display prefs, toggled from the
// settings menu (issue #381). While the prefs load (or with no row yet) both default to shown, so
// a transient prefs-query miss never hides them.
const visibility = useCollectionVisibilityQuery(gameId)
const showValueChart = computed(() => visibility.data.value?.show_value_chart ?? true)
const showMovers = computed(() => visibility.data.value?.show_movers ?? true)
// The movers are a rate-limited read, so an open panel waits for the prefs' first answer, or their
// first failure, which falls back to showing it. Hiding them also forgets that they were open.
const moversPending = computed(
  () => visibility.isPending.value && visibility.failureCount.value === 0,
)
watch(
  showMovers,
  (shown) => {
    if (!shown && openInsight.value === 'movers') openInsight.value = ''
  },
  { immediate: true },
)
// Whether the value chart is open, remembered per device. It starts closed: open, it
// pushes the holdings down the page, and its history is a rate-limited analytics read that a closed
// chart never makes.
const chartOpen = persistedRef<'open' | 'closed'>(
  'tcglense_collection_value_chart',
  'closed',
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

      <CollectionRotationBanner :game="game" />

      <HoldingsLanding
        v-model:change-window="changeWindow"
        :chart-open="showValueChart && chartOpen === 'open'"
        :landing="landing"
        :movers="showMovers"
        :movers-pending="moversPending"
        buildable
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
      </HoldingsLanding>
    </template>
  </div>
</template>
