<script setup lang="ts">
import { computed, useSlots } from 'vue'
import { Heart, LayoutGrid, Library } from '@lucide/vue'
import HoldingBreakdownPanel from '@/components/holdings/HoldingBreakdownPanel.vue'
import HoldingOverview from '@/components/holdings/HoldingOverview.vue'
import HoldingSetProgress from '@/components/holdings/HoldingSetProgress.vue'
import HoldingsSection from '@/components/holdings/HoldingsSection.vue'
import { Button } from '@/components/ui/button'
import { Skeleton } from '@/components/ui/skeleton'
import type { HoldingsLandingState } from '@/composables/useHoldingsLanding'
import type { CollectionValueChange, MoverWindow } from '@/lib/api'

// Everything under a holdings landing's title: the value card beside the leading sets, the
// analytics panels, then the holdings themselves. Collection, wish list and both public mirrors
// all draw this one page; each differs by the surface it gave `useHoldingsLanding` and by what it
// puts in the two slots:
//   `chart`   the value history, inside the value card (collection only);
//   `panels`  further analytics beside the breakdown (collection only).
const props = defineProps<{
  landing: HoldingsLandingState
  valueChange?: CollectionValueChange
  valueChangePending?: boolean
}>()
const changeWindow = defineModel<MoverWindow>('changeWindow')
const chartOpen = defineModel<boolean>('chartOpen', { default: false })
const slots = useSlots()

const {
  game,
  list,
  handle,
  countNoun,
  hasBreakdown,
  breakdown,
  breakdownPending,
  breakdownError,
  breakdownExpanded,
  hasStats,
  hasAnyHoldings,
  overviewPending,
  isEmpty,
  heldSets,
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
// The value card and the leading sets sit side by side only around an open chart: without it the
// card is a few figures tall, and the list beside it would leave it mostly blank.
const sideBySide = computed(
  () => chartOpen.value && !!slots.chart && (progressPending.value || heldSets.value.length > 0),
)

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
  <div
    v-if="overviewPending"
    class="mb-8 grid gap-4"
    :class="chartOpen ? 'xl:grid-cols-[5fr_3fr]' : ''"
    aria-hidden="true"
  >
    <Skeleton
      class="rounded-xl"
      :class="chartOpen ? 'h-168' : $slots.chart ? 'h-101 md:h-78 xl:h-55' : 'h-44 xl:h-26'"
    />
    <Skeleton class="h-28 rounded-xl md:h-50" :class="chartOpen ? 'xl:h-168' : 'xl:h-28'" />
    <Skeleton
      v-if="hasBreakdown"
      class="rounded-xl"
      :class="[
        $slots.panels ? 'h-72 md:h-28 xl:h-20' : 'h-20 md:h-16',
        chartOpen ? 'xl:col-span-2' : '',
      ]"
    />
  </div>
  <template v-else-if="hasAnyHoldings">
    <div class="mb-4 grid gap-4" :class="sideBySide ? 'xl:grid-cols-[5fr_3fr]' : ''">
      <HoldingOverview
        v-model:change-window="changeWindow"
        v-model:chart-open="chartOpen"
        :landing="landing"
        :value-change="valueChange"
        :value-change-pending="valueChangePending"
      >
        <template v-if="$slots.chart" #chart><slot name="chart" /></template>
      </HoldingOverview>
      <Skeleton
        v-if="progressPending"
        class="h-28 rounded-xl md:h-50"
        :class="sideBySide ? 'xl:h-auto' : 'xl:h-28'"
        aria-hidden="true"
      />
      <HoldingSetProgress v-else :landing="landing" :column="sideBySide" />
    </div>
    <!-- The panels share a row while closed; an open one takes the full width. -->
    <div class="mb-8 flex flex-col gap-4 empty:-mt-4 md:flex-row md:flex-wrap">
      <HoldingBreakdownPanel
        v-if="hasBreakdown && hasStats"
        v-model:expanded="breakdownExpanded"
        :game="game"
        :breakdown="breakdown"
        :pending="breakdownPending"
        :error="breakdownError"
        :count-noun="countNoun"
        class="min-w-0"
        :class="breakdownExpanded ? 'md:basis-full' : 'md:flex-1 md:basis-48'"
      />
      <slot name="panels" />
    </div>
  </template>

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
