<script setup lang="ts">
import { computed } from 'vue'
import { RouterLink } from 'vue-router'
import { useCurrency } from '@/composables/useCurrency'
import type { HoldingsLandingState } from '@/composables/useHoldingsLanding'
import { leadingSets } from '@/lib/holdingOverview'

// The panel beside the value: the sets that matter most, read off the held sets the landing
// already loads. "Set progress" on a collection; on a wish list, where completing a set isn't the
// point, each set's share of the cost. A strip to swipe on a phone, tiles from md, and with
// `column` a list beside the open value chart on a desktop.
const props = defineProps<{ landing: HoldingsLandingState; column?: boolean }>()
const { game, basePath, heldSets, countNoun } = props.landing
const money = useCurrency()

const wanted = countNoun === 'wanted'
const title = wanted ? 'Cost by set' : 'Set progress'
const sets = computed(() =>
  leadingSets(heldSets.value, countNoun, money.formatUsd, props.column ? 9 : 6),
)
</script>

<template>
  <section
    v-if="sets.length"
    class="min-w-0"
    :class="column ? 'xl:bg-card xl:rounded-xl xl:border xl:p-5 xl:shadow-sm' : ''"
    aria-labelledby="set-progress-heading"
  >
    <div class="mb-2 flex items-baseline justify-between gap-3">
      <h2 id="set-progress-heading" class="text-base font-semibold">{{ title }}</h2>
      <span v-if="heldSets.length > sets.length" class="text-muted-foreground text-xs">
        Top {{ sets.length }} of {{ heldSets.length.toLocaleString() }} sets
      </span>
    </div>
    <ul
      class="-mx-4 flex snap-x scroll-px-4 gap-3 overflow-x-auto px-4 pb-1 md:mx-0 md:grid md:grid-cols-3 md:overflow-visible md:px-0"
      :class="column ? 'xl:-mx-2 xl:grid-cols-1 xl:gap-0' : 'xl:grid-cols-6'"
    >
      <li v-for="set in sets" :key="set.code" class="w-44 shrink-0 snap-start md:w-auto">
        <RouterLink
          :to="`${basePath}/${game}/sets/${set.code}`"
          class="bg-card hover:bg-accent/40 focus-visible:ring-ring/50 block rounded-xl border p-3 transition-colors outline-none focus-visible:ring-3"
          :class="column ? 'xl:rounded-lg xl:border-0 xl:bg-transparent xl:px-2 xl:py-1.5' : ''"
        >
          <span class="block truncate text-sm font-medium" :title="set.name">{{ set.name }}</span>
          <span
            class="text-muted-foreground mt-0.5 flex items-baseline justify-between gap-2 text-xs tabular-nums"
          >
            <span>{{ set.detail }}</span>
            <span v-if="set.value" class="text-foreground font-medium">{{ set.value }}</span>
          </span>
          <span class="bg-muted mt-1.5 block h-1.5 overflow-hidden rounded-full" aria-hidden="true">
            <span
              class="bg-primary block h-full rounded-full"
              :style="{ width: `${set.percent}%` }"
            />
          </span>
        </RouterLink>
      </li>
    </ul>
  </section>
</template>
