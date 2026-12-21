<script setup lang="ts">
import { computed } from 'vue'
import { shareOf } from '@/lib/commanderStats'
import { plural } from '@/lib/plural'

// New commanders per year of first printing, as a column per year (the deck curve's strip
// idiom, `DeckStatBars`), for whatever the page has picked — one identity, or all of them.
// Every year keeps its track so a quiet year reads as a gap rather than vanishing; only the
// first and last years and each decade are labelled under the strip, so thirty-odd columns
// still fit a phone. Each column's accessible label is its year and count; the line above the
// strip says the total and the busiest year in words. One chart-palette hue, no accent.
const props = defineProps<{ years: readonly number[]; counts: readonly number[] }>()

const max = computed(() => Math.max(0, ...props.counts))
const total = computed(() => props.counts.reduce((sum, count) => sum + count, 0))
const busiest = computed(() => {
  let best = -1
  props.counts.forEach((count, i) => {
    if (count > 0 && (best < 0 || count > (props.counts[best] ?? 0))) best = i
  })
  return best < 0 ? null : { year: props.years[best], count: props.counts[best] ?? 0 }
})

function labelled(year: number, i: number): boolean {
  return i === 0 || i === props.years.length - 1 || year % 10 === 0
}
</script>

<template>
  <div>
    <p class="text-muted-foreground text-xs">
      {{ plural(total, 'commander') }} dated
      <template v-if="busiest">
        · busiest year {{ busiest.year }} (+{{ busiest.count.toLocaleString('en-US') }})
      </template>
    </p>
    <div
      class="mt-2 grid h-28 auto-cols-fr grid-flow-col items-end gap-px sm:gap-0.5"
      data-testid="growth-chart"
    >
      <div
        v-for="(year, i) in years"
        :key="year"
        class="bg-muted/60 flex h-full flex-col justify-end overflow-hidden rounded-t-sm"
        role="img"
        :aria-label="`${year}: ${plural(counts[i] ?? 0, 'new commander')}`"
        :title="`${year}: ${plural(counts[i] ?? 0, 'new commander')}`"
      >
        <div
          v-if="(counts[i] ?? 0) > 0"
          class="bg-chart-1 rounded-t-sm"
          :style="{ height: shareOf(counts[i] ?? 0, max) }"
        />
      </div>
    </div>
    <div class="mt-1 grid auto-cols-fr grid-flow-col gap-px sm:gap-0.5" aria-hidden="true">
      <span
        v-for="(year, i) in years"
        :key="year"
        class="text-muted-foreground overflow-visible text-[0.65rem] whitespace-nowrap tabular-nums"
        :class="i === years.length - 1 ? 'text-right' : ''"
      >
        <template v-if="labelled(year, i)">{{ year }}</template>
      </span>
    </div>
  </div>
</template>
