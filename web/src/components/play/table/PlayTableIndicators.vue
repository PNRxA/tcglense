<script setup lang="ts">
import { computed } from 'vue'
import { Castle, Crown, Moon, Sun } from '@lucide/vue'
import { usePlayTableContext } from '@/composables/usePlayTable'
import { DAY_NIGHT_LABELS, DESIGNATION_LABELS } from '@/lib/playCounters'
import { seatColor } from '@/lib/playTable'
import type { PlayDesignation } from '@/lib/api/play'

// The table-wide state, always in view on the turn bar: whether it is day or night, and who
// is the monarch / has the initiative. Nothing at all while none of them is set.
//
// Read-only — the controls are in my totals (`PlayTrackerControls`). On a compact bar the
// words go and the icons stay (with the holder's seat colour), each with a full label.
const table = usePlayTableContext()

const compact = computed(() => table.compact.value)
const dayNight = computed(() => table.store.table.day_night)

const holders = computed(() =>
  (['monarch', 'initiative'] as PlayDesignation[]).flatMap((designation) => {
    const id = table.store.table[designation]
    if (id === null) return []
    const seat = table.store.seatById(id)
    const name = seat?.name ?? 'a player who left'
    const mine = id === table.store.mySeatId
    return [
      {
        designation,
        icon: designation === 'monarch' ? Crown : Castle,
        color: seat ? seatColor(seat.seat_index) : null,
        text: mine ? 'You' : name,
        label: `${DESIGNATION_LABELS[designation]}: ${mine ? `you (${name})` : name}`,
      },
    ]
  }),
)
</script>

<template>
  <ul
    v-if="dayNight || holders.length > 0"
    class="flex shrink-0 items-center gap-1 text-[0.7rem]"
    aria-label="Table state"
    data-play-table-indicators
  >
    <li
      v-if="dayNight"
      class="bg-muted text-foreground flex items-center gap-1 rounded-full px-1.5 py-0.5"
      :aria-label="`It is ${DAY_NIGHT_LABELS[dayNight].toLowerCase()}`"
      :title="`It is ${DAY_NIGHT_LABELS[dayNight].toLowerCase()}`"
      data-play-indicator="day_night"
    >
      <component :is="dayNight === 'day' ? Sun : Moon" class="size-3" aria-hidden="true" />
      <span v-if="!compact">{{ DAY_NIGHT_LABELS[dayNight] }}</span>
    </li>
    <li
      v-for="holder in holders"
      :key="holder.designation"
      class="bg-info/15 text-info flex max-w-36 items-center gap-1 rounded-full px-1.5 py-0.5"
      :aria-label="holder.label"
      :title="holder.label"
      :data-play-indicator="holder.designation"
    >
      <component :is="holder.icon" class="size-3 shrink-0" aria-hidden="true" />
      <span
        v-if="holder.color"
        class="size-1.5 shrink-0 rounded-full"
        :style="{ backgroundColor: holder.color }"
        aria-hidden="true"
      />
      <span v-if="!compact" class="truncate">{{ holder.text }}</span>
    </li>
  </ul>
</template>
