<script setup lang="ts">
import { computed, toRef } from 'vue'
import { Import, Layers, ScanLine } from '@lucide/vue'
import { RouterLink } from 'vue-router'
import PriceChart from '@/components/cards/PriceChart.vue'
import HomePanel from '@/components/home/HomePanel.vue'
import HoldingStatList from '@/components/shared/HoldingStatList.vue'
import StatChangeLine from '@/components/shared/StatChangeLine.vue'
import { Skeleton } from '@/components/ui/skeleton'
import type { useHomeCollection } from '@/composables/useHomeCollection'
import { getCollectionValueHistory, type PriceRange } from '@/lib/api'
import { scanRoute } from '@/lib/scanDestination'
import { useAuthStore } from '@/stores/auth'

// Home's lead block: what the collection is worth, how that moved, and its history. A collection
// with nothing in it yet gets the three ways to start one instead.
const props = defineProps<{ game: string; collection: ReturnType<typeof useHomeCollection> }>()
const game = toRef(props, 'game')
const {
  pending,
  failed,
  isEmpty,
  totalValue,
  change,
  changePending,
  changeWindow,
  stats,
  showChart,
  retry,
} = props.collection
const landing = computed(() => `/collection/${game.value}`)
const waysToStart = computed(() => [
  {
    icon: ScanLine,
    label: 'Scan cards',
    hint: 'Match them with your camera',
    to: scanRoute({ kind: 'collection' }),
  },
  {
    icon: Import,
    label: 'Import a list',
    hint: 'Archidekt, Moxfield, ManaBox and more',
    to: landing.value,
  },
  {
    icon: Layers,
    label: 'Browse cards',
    hint: 'Add them as you find them',
    to: `/cards/${game.value}`,
  },
])

const auth = useAuthStore()
function fetchValueHistory(range: PriceRange) {
  return auth.authFetch((token) => getCollectionValueHistory(token, game.value, range))
}
</script>

<template>
  <HomePanel
    :title="isEmpty ? 'Start your collection' : 'Your collection'"
    :to="isEmpty ? undefined : landing"
    link-label="Open your collection"
    :pending="pending"
    :error="failed ? 'Couldn\'t load your collection.' : null"
    @retry="retry"
  >
    <template #loading>
      <div aria-hidden="true">
        <Skeleton class="h-10 w-44" />
        <Skeleton class="mt-6 ml-auto h-9 w-64 max-w-full" />
        <Skeleton class="mt-4 h-64 w-full rounded-xl" />
        <Skeleton class="mt-6 h-12 w-full" />
      </div>
    </template>

    <template v-if="isEmpty">
      <p class="text-muted-foreground max-w-prose text-sm text-pretty">
        Add the cards you own and this page shows what they are worth, day by day, and which of them
        are moving.
      </p>
      <ul class="mt-4 grid gap-3 sm:grid-cols-3">
        <li v-for="way in waysToStart" :key="way.label">
          <RouterLink
            :to="way.to"
            class="hover:border-ring/60 hover:bg-accent/40 focus-visible:ring-ring/50 flex h-full items-center gap-3 rounded-lg border p-4 transition-colors outline-none focus-visible:ring-3"
          >
            <span
              class="bg-primary/10 text-primary flex size-10 shrink-0 items-center justify-center rounded-lg"
            >
              <component :is="way.icon" class="size-5" aria-hidden="true" />
            </span>
            <span class="min-w-0">
              <span class="block text-sm font-medium">{{ way.label }}</span>
              <span class="text-muted-foreground block text-xs">{{ way.hint }}</span>
            </span>
          </RouterLink>
        </li>
      </ul>
    </template>

    <template v-else>
      <div class="flex flex-wrap items-baseline gap-x-4 gap-y-1">
        <p v-if="totalValue" class="font-heading text-4xl font-bold tracking-tight tabular-nums">
          <span class="sr-only">Total value: </span>{{ totalValue }}
        </p>
        <p v-else class="text-muted-foreground">Nothing you own has a price yet.</p>
        <StatChangeLine
          v-if="totalValue"
          :change="change"
          :window="changeWindow"
          :pending="changePending"
          pickable
          @pick="changeWindow = $event"
        />
      </div>
      <PriceChart
        v-if="showChart"
        class="mt-4"
        title="Collection value"
        empty-text="No value history for this range yet."
        :series-labels="{ primary: 'Cards', secondary: 'Sealed products' }"
        :query-key="['collection-value-history', game]"
        :fetcher="fetchValueHistory"
        toggleable
        frameless
      />
      <HoldingStatList :items="stats" class="mt-5 border-t pt-4" />
    </template>
  </HomePanel>
</template>
