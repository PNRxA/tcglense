<script setup lang="ts">
import { computed } from 'vue'
import { seatMarkers, type SeatMarker } from '@/lib/playCounters'
import type { PlaySeatSnapshot, PlayTableState } from '@/lib/api/play'

// Everything public a seat carries beyond its life total, as chips: the designations it holds
// (the monarch, the initiative), its flags (the city's blessing) and every non-zero player
// counter (poison first, and still the loud one).
//
// One component for the three places a seat is read — an opponent's board, the phone's
// opponent strip and my own totals — so what the table shows about a seat can't drift between
// them. The vocabulary and order live in `lib/playCounters` (`seatMarkers`).
//
// A seat can hold twelve counters plus its designations, which is more chips than a phone's
// strip has width for: `limit` shows the first few and folds the rest into a "+N" chip whose
// title and label list every one of them. Without a limit the chips wrap.
const props = withDefaults(
  defineProps<{
    seat: Pick<PlaySeatSnapshot, 'id' | 'counters' | 'flags'>
    table: PlayTableState | null
    /** Leave the player counters out (my own panel lists them as steppers). */
    counters?: boolean
    /** Show at most this many chips, then "+N"; `0` = all of them, wrapping. */
    limit?: number
    /** One line, smaller type: the phone strip. */
    dense?: boolean
  }>(),
  { counters: true, limit: 0, dense: false },
)

const markers = computed(() => seatMarkers(props.seat, props.table, { counters: props.counters }))
const shown = computed(() =>
  props.limit > 0 && markers.value.length > props.limit
    ? markers.value.slice(0, Math.max(1, props.limit - 1))
    : markers.value,
)
const hidden = computed(() => markers.value.slice(shown.value.length))
const hiddenLabel = computed(() => hidden.value.map((marker) => marker.label).join(', '))

function tone(marker: SeatMarker): string {
  switch (marker.tone) {
    case 'poison':
      return 'bg-destructive/15 text-destructive font-semibold'
    case 'designation':
      return 'bg-info/15 text-info'
    default:
      return 'bg-muted text-foreground'
  }
}
</script>

<template>
  <!-- Spans with list roles rather than a <ul>: the phone strip renders this inside a
    <button>, where only phrasing content is valid. -->
  <span
    v-if="markers.length > 0"
    role="list"
    class="flex items-center"
    :class="
      dense ? 'flex-nowrap gap-0.5 overflow-hidden text-[0.6rem]' : 'flex-wrap gap-1 text-[0.7rem]'
    "
    aria-label="Counters and designations"
    data-play-seat-markers
  >
    <span
      v-for="marker in shown"
      :key="marker.key"
      role="listitem"
      class="shrink-0 rounded whitespace-nowrap"
      :class="[tone(marker), dense ? 'px-0.5 leading-4' : 'px-1.5 py-0.5']"
      :aria-label="marker.label"
      :title="marker.label"
    >
      {{ dense ? marker.short : marker.text }}
    </span>
    <span
      v-if="hidden.length > 0"
      role="listitem"
      class="bg-muted text-muted-foreground shrink-0 rounded whitespace-nowrap"
      :class="dense ? 'px-0.5 leading-4' : 'px-1.5 py-0.5'"
      :aria-label="`${hidden.length} more: ${hiddenLabel}`"
      :title="hiddenLabel"
      data-play-markers-more
    >
      +{{ hidden.length }}
    </span>
  </span>
</template>
