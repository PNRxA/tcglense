<script setup lang="ts">
import { computed } from 'vue'
import { ArrowRight } from '@lucide/vue'
import { RouterLink } from 'vue-router'
import HoldingSetTile from '@/components/holdings/HoldingSetTile.vue'
import { useCurrency } from '@/composables/useCurrency'
import type { HoldingsLandingState } from '@/composables/useHoldingsLanding'
import { leadingSets } from '@/lib/holdingOverview'
import { setProgressPath } from '@/lib/setProgress'

// The strip under the value: the sets that matter most, read off the held sets the landing
// already loads. "Set progress" on a collection; on a wish list, where completing a set isn't the
// point, each set's share of the cost. Swiped on a phone, tiles from md. The reader's own
// collection links to the page with every held set.
const props = defineProps<{ landing: HoldingsLandingState }>()
const { game, list, handle, basePath, heldSets, countNoun } = props.landing
const money = useCurrency()

const wanted = countNoun === 'wanted'
const title = wanted ? 'Cost by set' : 'Set progress'
const sets = computed(() => leadingSets(heldSets.value, countNoun, money.formatUsd, 6))
const showAll = computed(() =>
  list === 'collection' && !handle.value ? setProgressPath(game.value) : null,
)
</script>

<template>
  <section v-if="sets.length" class="min-w-0" aria-labelledby="set-progress-heading">
    <div class="mb-2 flex items-baseline justify-between gap-3">
      <h2 id="set-progress-heading" class="text-base font-semibold">{{ title }}</h2>
      <div v-if="heldSets.length > sets.length" class="flex items-baseline gap-3">
        <!-- The narrowest phones have room for the link alone. -->
        <span class="text-muted-foreground text-xs" :class="{ 'max-[359px]:hidden': showAll }">
          Top {{ sets.length }} of {{ heldSets.length.toLocaleString() }} sets
        </span>
        <!-- A full-height touch target that takes no more of the row than its text. -->
        <RouterLink
          v-if="showAll"
          :to="showAll"
          aria-label="Show all set progress"
          class="text-primary focus-visible:ring-ring/50 -my-3 inline-flex min-h-11 shrink-0 items-center gap-1 rounded-sm text-sm font-medium underline-offset-4 outline-none hover:underline focus-visible:ring-3 md:-my-1.5 md:min-h-8"
        >
          Show all
          <ArrowRight class="size-4" aria-hidden="true" />
        </RouterLink>
      </div>
    </div>
    <ul
      class="-mx-4 flex snap-x scroll-px-4 gap-3 overflow-x-auto px-4 pb-1 md:mx-0 md:grid md:grid-cols-3 md:overflow-visible md:px-0 xl:grid-cols-6"
    >
      <li v-for="set in sets" :key="set.code" class="w-44 shrink-0 snap-start md:w-auto">
        <HoldingSetTile :set="set" :to="`${basePath}/${game}/sets/${set.code}`" />
      </li>
    </ul>
  </section>
</template>
