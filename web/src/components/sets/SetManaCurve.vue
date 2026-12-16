<script setup lang="ts">
import { computed } from 'vue'
import type { SetStatBucket } from '@/lib/api'
import { countOf } from '@/lib/setStats'

// The set's mana curve as columns, `0`..`6` then `7+`, with each column's card count printed
// under it. Lands and the non-cast layouts (tokens, emblems, art cards) aren't on it — the
// server's `curve_cards` is the denominator, named in the footnote.
const props = defineProps<{
  buckets: SetStatBucket[]
  curveCards: number
  averageManaValue: number | null
}>()

const tallest = computed(() => Math.max(1, ...props.buckets.map((b) => b.count)))
</script>

<template>
  <section class="min-w-0">
    <h3 class="mb-3 text-sm font-semibold">Mana curve</h3>
    <div class="grid auto-cols-fr grid-flow-col gap-1">
      <div v-for="bucket in buckets" :key="bucket.key" class="min-w-0">
        <div
          class="bg-muted flex h-20 flex-col justify-end overflow-hidden rounded-sm"
          role="img"
          :aria-label="`Mana value ${bucket.key}: ${countOf(bucket.count, 'card')}`"
        >
          <div
            class="bg-primary rounded-sm"
            :class="bucket.count > 0 ? 'min-h-0.5' : ''"
            :style="{ height: `${(bucket.count / tallest) * 100}%` }"
          />
        </div>
        <p class="mt-1 text-center text-[0.7rem] font-medium tabular-nums" aria-hidden="true">
          {{ bucket.key }}
        </p>
        <p class="text-muted-foreground text-center text-[0.65rem] tabular-nums" aria-hidden="true">
          {{ bucket.count.toLocaleString() }}
        </p>
      </div>
    </div>
    <p class="text-muted-foreground mt-2 text-xs">
      {{ countOf(curveCards, 'card') }}, lands and tokens excluded<template
        v-if="averageManaValue != null"
      >
        · average {{ averageManaValue.toFixed(2) }}</template
      >
    </p>
  </section>
</template>
