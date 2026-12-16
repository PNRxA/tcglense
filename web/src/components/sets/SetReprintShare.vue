<script setup lang="ts">
import { computed } from 'vue'
import type { SetReprints } from '@/lib/api'
import { countOf, formatShare, reprintSegments } from '@/lib/setStats'

// New cards vs reprints, over the set's distinct cards: one stacked bar and its legend. A card
// is new when it was first printed in this set; "unknown" is a card no printing flags either
// way — never counted as new.
const props = defineProps<{ reprints: SetReprints }>()

const segments = computed(() => reprintSegments(props.reprints))
const FILL: Record<string, string> = {
  new: 'bg-primary',
  reprint: 'bg-muted-foreground',
  unknown: 'bg-muted-foreground/35',
}
</script>

<template>
  <section class="min-w-0">
    <h3 class="mb-3 text-sm font-semibold">New cards vs reprints</h3>
    <div class="bg-muted flex h-3 overflow-hidden rounded-full">
      <div
        v-for="segment in segments"
        :key="segment.key"
        class="h-full"
        :class="FILL[segment.key]"
        :style="{ width: `${segment.share * 100}%` }"
        role="img"
        :aria-label="`${segment.label}: ${countOf(segment.count, 'card')}, ${formatShare(segment.share)}`"
      />
    </div>
    <ul class="mt-2 flex flex-wrap gap-x-4 gap-y-1 text-xs">
      <li v-for="segment in segments" :key="segment.key" class="flex items-center gap-1.5">
        <span class="size-2.5 rounded-sm" :class="FILL[segment.key]" aria-hidden="true" />
        <span>{{ segment.label }}</span>
        <span class="text-muted-foreground tabular-nums">
          {{ segment.count.toLocaleString() }} · {{ formatShare(segment.share) }}
        </span>
      </li>
    </ul>
    <p class="text-muted-foreground mt-2 text-xs">
      Of the set's distinct cards; a new card was first printed here.
    </p>
  </section>
</template>
