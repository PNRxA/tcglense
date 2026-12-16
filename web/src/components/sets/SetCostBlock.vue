<script setup lang="ts">
import { computed } from 'vue'
import { RouterLink } from 'vue-router'
import { useCurrency } from '@/composables/useCurrency'
import type { SetCost } from '@/lib/api'
import { countOf, formatShare } from '@/lib/setStats'
import { cardPath } from '@/lib/universalSearch'

// What it costs to own one of each printing in the set, each in its cheapest finish (the
// collection's own "missing from this set" value), with how many printings that covers, the
// dearest five by that price and — once enough printings are priced for it to mean anything —
// how much of the total those five are. Money renders in the viewer's display currency.
const props = defineProps<{ game: string; cost: SetCost }>()

const money = useCurrency()
const share = computed(() => props.cost.top_share)
</script>

<template>
  <section class="min-w-0">
    <h3 class="mb-3 text-sm font-semibold">Cost to complete</h3>
    <p class="text-2xl font-semibold tabular-nums">{{ money.formatUsd(cost.total_usd) }}</p>
    <p class="text-muted-foreground mt-1 text-xs">
      One of each printing, cheapest finish ·
      {{ countOf(cost.priced, 'printing') }} priced<template v-if="cost.unpriced > 0"
        >, {{ countOf(cost.unpriced, 'printing') }} without a price (not counted)</template
      >
    </p>

    <div v-if="share != null" class="mt-4">
      <p class="text-xs">
        The top {{ cost.top.length }} are
        <span class="font-semibold tabular-nums">{{ formatShare(share) }}</span>
        of the total
        <span class="text-muted-foreground tabular-nums"
          >({{ money.formatUsd(cost.top_usd) }})</span
        >
      </p>
      <div class="bg-muted mt-1.5 h-2 overflow-hidden rounded-full">
        <div
          class="bg-primary h-full rounded-full"
          :style="{ width: `${share * 100}%` }"
          role="img"
          :aria-label="`Top ${cost.top.length} printings: ${formatShare(share)} of the cost`"
        />
      </div>
    </div>

    <h4 class="text-muted-foreground mt-4 text-xs font-semibold tracking-wide uppercase">
      Most valuable printings
    </h4>
    <ol class="mt-1.5 space-y-0.5">
      <li v-for="card in cost.top" :key="card.id">
        <RouterLink
          :to="cardPath(game, card.id)"
          class="hover:bg-muted/50 -mx-2 flex items-baseline gap-3 rounded-md px-2 py-1 text-sm"
        >
          <span class="min-w-0 flex-1 truncate" :title="card.name">{{ card.name }}</span>
          <span class="text-muted-foreground shrink-0 text-xs tabular-nums">
            #{{ card.collector_number }}<template v-if="card.foil"> · foil</template>
          </span>
          <span class="shrink-0 font-medium tabular-nums">
            {{ money.formatUsd(card.price_usd) }}
          </span>
        </RouterLink>
      </li>
    </ol>
  </section>
</template>
