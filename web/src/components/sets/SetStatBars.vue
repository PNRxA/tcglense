<script setup lang="ts">
import { swatchStyle } from '@/lib/holdingBreakdown'
import { countOf, formatShare, type StatBar } from '@/lib/setStats'

// One distribution of the set stats panel as labelled rows: a bar per bucket whose length is
// its share of the stat's denominator (the set's cards or printings — `noun` names which), with
// the exact count and the percent beside it. The fill is a design-token class, or for the
// colour stat the mana swatch + edge `lib/setStats` hands over (the holdings breakdown's own).
defineProps<{
  title: string
  bars: StatBar[]
  noun: 'card' | 'printing'
  /** A footnote under the bars (e.g. that a multi-typed card counts in each type). */
  note?: string
}>()
</script>

<template>
  <section class="min-w-0">
    <h3 class="mb-3 text-sm font-semibold">{{ title }}</h3>
    <ul class="space-y-2">
      <li v-for="bar in bars" :key="bar.key">
        <div class="mb-1 flex items-baseline justify-between gap-3 text-xs">
          <span class="min-w-0 truncate">{{ bar.label }}</span>
          <span class="text-muted-foreground shrink-0 tabular-nums">
            {{ bar.count.toLocaleString() }}
            <span aria-hidden="true"> · </span>
            {{ formatShare(bar.share) }}
          </span>
        </div>
        <div class="bg-muted h-2 overflow-hidden rounded-full">
          <div
            class="h-full rounded-full transition-[width]"
            :class="[bar.fillClass, bar.share > 0 ? 'min-w-0.5' : '']"
            :style="{
              width: `${bar.share * 100}%`,
              ...(bar.fillColor ? swatchStyle(bar.fillColor, bar.fillEdge) : {}),
            }"
            role="img"
            :aria-label="`${bar.label}: ${countOf(bar.count, noun)}, ${formatShare(bar.share)}`"
          />
        </div>
      </li>
    </ul>
    <p v-if="note" class="text-muted-foreground mt-2 text-xs">{{ note }}</p>
  </section>
</template>
