<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import AlmanacChartCard from '@/components/stats/AlmanacChartCard.vue'
import type { AlmanacFunctionTags } from '@/lib/api'
import { CHART_COLORS, formatShare, type YearSeries } from '@/lib/almanac'
import {
  biggestTagMove,
  tagShareSeries,
  tagTrendCaption,
  tagYearSpan,
} from '@/lib/almanacFunctionTags'

// The top function tags' share of each year's new cards, as lines. Twelve tags but five
// validated chart colours, so at most five are drawn at once: each tag switched on takes the
// lowest free colour and keeps it while it stays on — switching another tag never repaints it
// (the colour is the tag's own while shown, never its rank). The top three start on, with
// the biggest mover the caption names.
const props = defineProps<{ tags: AlmanacFunctionTags }>()

const MAX_SHOWN = CHART_COLORS.length
const span = computed(() => tagYearSpan(props.tags))
const all = computed(() => tagShareSeries(span.value, props.tags))

/** Tag slug → its colour slot, for the tags switched on. */
const slots = ref(new Map<string, number>())
watch(
  () => props.tags.trends.map((t) => t.slug).join(','),
  () => {
    // The top three, plus the tag the caption names (the biggest mover) so the takeaway is
    // always drawn; the fourth tag when the mover is already among the three.
    const move = biggestTagMove(props.tags)?.slug
    const first = all.value.slice(0, 3).map((s) => s.key)
    const fourth = move && !first.includes(move) ? move : all.value[3]?.key
    const on = fourth ? [...first, fourth] : first
    slots.value = new Map(on.map((key, i) => [key, i]))
  },
  { immediate: true },
)

function toggle(key: string) {
  const next = new Map(slots.value)
  if (next.has(key)) {
    if (next.size > 1) next.delete(key)
  } else if (next.size < MAX_SHOWN) {
    const used = new Set(next.values())
    next.set(key, [...Array(MAX_SHOWN).keys()].find((i) => !used.has(i))!)
  }
  slots.value = next
}

const shown = computed<YearSeries[]>(() =>
  all.value
    .filter((s) => slots.value.has(s.key))
    .map((s) => ({ ...s, color: CHART_COLORS[slots.value.get(s.key)!]! })),
)
const full = computed(() => slots.value.size >= MAX_SHOWN)
const caption = computed(() => tagTrendCaption(props.tags))
</script>

<template>
  <AlmanacChartCard
    data-chart="tag-trends"
    title="Function tags over time"
    :caption="caption"
    :span="span"
    :series="shown"
    kind="line"
    :format="formatShare"
    :partial-year="tags.partial_year"
    :legend="false"
    note="Share of each year's new cards carrying the tag."
  >
    <template #controls>
      <div class="mt-3 flex flex-wrap gap-1.5" role="group" aria-label="Tags to chart">
        <button
          v-for="s in all"
          :key="s.key"
          type="button"
          class="inline-flex h-7 items-center gap-1.5 rounded-md border px-2 text-xs transition-colors disabled:opacity-50"
          :class="
            slots.has(s.key)
              ? 'bg-muted text-foreground'
              : 'text-muted-foreground hover:text-foreground'
          "
          :aria-pressed="slots.has(s.key)"
          :disabled="!slots.has(s.key) && full"
          :title="
            !slots.has(s.key) && full
              ? `Up to ${MAX_SHOWN} at once — switch one off first`
              : undefined
          "
          @click="toggle(s.key)"
        >
          <span
            class="size-2 rounded-full"
            :class="slots.has(s.key) ? '' : 'ring-muted-foreground/60 ring-1'"
            :style="slots.has(s.key) ? { backgroundColor: CHART_COLORS[slots.get(s.key)!] } : {}"
            aria-hidden="true"
          />
          {{ s.label }}
        </button>
      </div>
    </template>
  </AlmanacChartCard>
</template>
