<script setup lang="ts">
import { computed } from 'vue'
import type { TrendStats } from '@/lib/api'
import { breadthShares } from '@/lib/trends'

// A market's breadth as one proportional bar: the share of priced items that rose (success),
// held (muted) and fell (destructive), left to right. Status tokens, not the chart palette —
// up/flat/down is state, which is what those tokens mean — and the bar is decorative: the
// counts are the accessible text (the image role's label), so nothing is said by colour alone.
const props = withDefaults(defineProps<{ stats: TrendStats; thin?: boolean }>(), {
  thin: false,
})
const shares = computed(() => breadthShares(props.stats))
const label = computed(
  () =>
    `${props.stats.up} up, ${props.stats.unchanged} unchanged, ${props.stats.down} down ` +
    `of ${props.stats.priced} priced`,
)
</script>

<template>
  <div
    class="bg-muted flex w-full overflow-hidden rounded-full"
    :class="thin ? 'h-1.5' : 'h-2.5'"
    role="img"
    :aria-label="label"
    :title="label"
  >
    <div class="bg-success h-full" :style="{ width: `${shares.up}%` }" />
    <div class="bg-muted-foreground/30 h-full" :style="{ width: `${shares.unchanged}%` }" />
    <div class="bg-destructive h-full" :style="{ width: `${shares.down}%` }" />
  </div>
</template>
