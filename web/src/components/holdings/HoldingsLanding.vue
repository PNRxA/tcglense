<script setup lang="ts">
import { computed } from 'vue'
import { Heart, LayoutGrid, Library } from '@lucide/vue'
import HoldingInsights from '@/components/holdings/HoldingInsights.vue'
import HoldingOverview from '@/components/holdings/HoldingOverview.vue'
import HoldingSetProgress from '@/components/holdings/HoldingSetProgress.vue'
import HoldingsSection from '@/components/holdings/HoldingsSection.vue'
import { Button } from '@/components/ui/button'
import { Skeleton } from '@/components/ui/skeleton'
import type { HoldingsLandingState } from '@/composables/useHoldingsLanding'
import type { CollectionValueChange, MoverWindow } from '@/lib/api'

// Everything under a holdings landing's title: the value card, the leading sets, the
// analytics panels, then the holdings themselves. Collection, wish list and both public mirrors
// all draw this one page; each differs by the surface it gave `useHoldingsLanding`, by which
// insights it offers beyond the breakdown (`movers`, `buildable`: collection only), and by the
// `chart` slot, the value history inside the value card (collection only).
const props = defineProps<{
  landing: HoldingsLandingState
  valueChange?: CollectionValueChange
  valueChangePending?: boolean
  movers?: boolean
  moversPending?: boolean
  buildable?: boolean
}>()
const changeWindow = defineModel<MoverWindow>('changeWindow')
const chartOpen = defineModel<boolean>('chartOpen', { default: false })

const {
  list,
  handle,
  hasStats,
  hasAnyHoldings,
  overviewPending,
  isEmpty,
  heldSetsPending,
  showAllSets,
  setShowAllSets,
  showSealed,
} = props.landing

// The first-run card replaces the (empty) holdings until the reader asks for the full set list.
const firstRun = computed(
  () => isEmpty.value && !handle.value && !showAllSets.value && !showSealed.value,
)
const progressPending = computed(() => hasStats.value && heldSetsPending.value)

const wishlist = list === 'wishlist'
const start = wishlist
  ? {
      icon: Heart,
      title: 'Start your wish list',
      body: 'Add a card or sealed product by name above, or scan cards you want. The list keeps a running total of what it would all cost.',
    }
  : {
      icon: Library,
      title: 'Start your collection',
      body: 'Add a card or sealed product by name above, scan your cards, or import a list from Archidekt, Moxfield, ManaBox or Mythic Tools.',
    }
</script>

<template>
  <!-- Shaped like the loaded page, so the answer lands in place. -->
  <div v-if="overviewPending" class="mb-4 grid gap-4" aria-hidden="true">
    <Skeleton
      class="rounded-xl"
      :class="
        !$slots.chart
          ? 'h-44 xl:h-26'
          : chartOpen
            ? 'h-190 md:h-167 xl:h-144'
            : 'h-101 md:h-78 xl:h-55'
      "
    />
    <Skeleton class="h-28 rounded-xl md:h-50 xl:h-28" />
  </div>
  <div v-else-if="hasAnyHoldings" class="mb-4 grid gap-4">
    <HoldingOverview
      v-model:change-window="changeWindow"
      v-model:chart-open="chartOpen"
      :landing="landing"
      :value-change="valueChange"
      :value-change-pending="valueChangePending"
    >
      <template v-if="$slots.chart" #chart><slot name="chart" /></template>
    </HoldingOverview>
    <Skeleton v-if="progressPending" class="h-28 rounded-xl md:h-50 xl:h-28" aria-hidden="true" />
    <HoldingSetProgress v-else :landing="landing" />
  </div>
  <!-- Empty on a surface with no insights, where the margins collapse into one. -->
  <div v-if="overviewPending || hasAnyHoldings" class="mb-8">
    <HoldingInsights
      :landing="landing"
      :movers="movers"
      :movers-pending="moversPending"
      :buildable="buildable"
    />
  </div>

  <div v-if="firstRun" class="bg-card rounded-xl border px-6 py-12 text-center shadow-sm">
    <div class="bg-muted mx-auto flex size-12 items-center justify-center rounded-lg">
      <component :is="start.icon" class="size-6" aria-hidden="true" />
    </div>
    <h2 class="mt-4 text-xl font-semibold tracking-tight">{{ start.title }}</h2>
    <p class="text-muted-foreground mx-auto mt-2 max-w-md text-sm">{{ start.body }}</p>
    <Button class="mt-6 h-11 md:h-9" @click="setShowAllSets(true)">
      <LayoutGrid />
      Browse all sets
    </Button>
  </div>
  <HoldingsSection v-else :landing="landing" />
</template>
