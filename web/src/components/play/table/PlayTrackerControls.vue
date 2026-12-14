<script setup lang="ts">
import { computed } from 'vue'
import { Button } from '@/components/ui/button'
import { usePlayTableContext } from '@/composables/usePlayTable'
import { DAY_NIGHT_LABELS, DESIGNATION_LABELS } from '@/lib/playCounters'
import type { PlayDayNight, PlayDesignation } from '@/lib/api/play'

// The table-wide trackers, from my seat: taking or giving up the monarch and the initiative,
// my city's blessing, and whether it is day or night.
//
// Manual records — taking the monarch draws nothing, the initiative ventures nowhere. What is
// offered is exactly what the engine would accept: "take" only when someone else (or nobody)
// holds it, "give up" only for the holder, each day/night choice only when it would change
// something, and nothing at all for a spectator, a seat that is out, or a game that isn't on.
// Lives in my totals (the desktop column and the phone's life sheet), so both layouts reach it.
const table = usePlayTableContext()

const seat = computed(() => table.store.mySeat)
const enabled = computed(() => table.canTrack.value)

const designations = computed(() =>
  (['monarch', 'initiative'] as PlayDesignation[]).map((designation) => {
    const holderId = table.store.table[designation]
    const mine = holderId !== null && holderId === table.store.mySeatId
    const holder = holderId === null ? null : (table.store.seatById(holderId) ?? null)
    const name = DESIGNATION_LABELS[designation].toLowerCase()
    return {
      designation,
      mine,
      label: mine ? `Give up the ${name}` : `Take the ${name}`,
      holder: holder && !mine ? holder.name : null,
    }
  }),
)

const blessing = computed(() => seat.value?.flags.includes('citys_blessing') ?? false)

const dayNightChoices: { value: PlayDayNight | null; label: string }[] = [
  { value: 'day', label: DAY_NIGHT_LABELS.day },
  { value: 'night', label: DAY_NIGHT_LABELS.night },
  { value: null, label: 'Neither' },
]
const dayNight = computed(() => table.store.table.day_night)

function toggleDesignation(designation: PlayDesignation, mine: boolean) {
  table.setDesignation(designation, !mine)
}

defineExpose({ designations })
</script>

<template>
  <div v-if="seat" class="space-y-1.5" data-play-trackers>
    <h3 class="text-muted-foreground text-[0.65rem] tracking-wide uppercase">Table</h3>
    <div v-for="row in designations" :key="row.designation" class="space-y-0.5">
      <Button
        variant="outline"
        size="sm"
        class="h-7 w-full text-xs"
        :disabled="!enabled"
        :data-play-designation="row.designation"
        @click="toggleDesignation(row.designation, row.mine)"
      >
        {{ row.label }}
      </Button>
      <p v-if="row.holder" class="text-muted-foreground truncate text-[0.6rem]">
        Held by {{ row.holder }}
      </p>
    </div>
    <Button
      variant="outline"
      size="sm"
      class="h-7 w-full text-xs"
      :class="blessing ? 'border-info/40 bg-info/15 text-info' : ''"
      :disabled="!enabled"
      :aria-pressed="blessing"
      data-play-flag="citys_blessing"
      @click="table.setSeatFlag('citys_blessing', !blessing)"
    >
      City's blessing
    </Button>
    <div class="grid grid-cols-3 gap-1" role="group" aria-label="Day or night">
      <Button
        v-for="choice in dayNightChoices"
        :key="choice.label"
        variant="outline"
        size="sm"
        class="h-7 px-1 text-xs"
        :class="dayNight === choice.value ? 'border-primary bg-accent/40' : ''"
        :disabled="!enabled || dayNight === choice.value"
        :aria-pressed="dayNight === choice.value"
        :data-play-day-night="choice.value ?? 'none'"
        @click="table.setDayNight(choice.value)"
      >
        {{ choice.label }}
      </Button>
    </div>
  </div>
</template>
