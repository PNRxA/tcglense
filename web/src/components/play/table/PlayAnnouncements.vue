<script setup lang="ts">
import { Dices } from '@lucide/vue'
import { usePlayTableContext } from '@/composables/usePlayTable'
import { usePlayAnnouncements } from '@/composables/usePlayAnnouncements'
import { logLine, seatColor } from '@/lib/playTable'
import type { PlayLogEntry } from '@/lib/api/play'

// What the dice said, where everyone can see it.
//
// A roll's result lives in the log — but on a phone or a tablet the log is a closed sheet, so
// a d20 landed and nobody at the table saw it. This banner shows each server-drawn outcome (a
// roll, a coin, an at-random pick) that arrives **live**, to every viewer, for a few seconds.
// The log stays the record; this is the moment.
//
// It is an overlay at the top of the screen — `PlayTableBanners` places it, never in the flow,
// so it shifts nothing — under a refusal banner when there is one (the same column, so neither
// covers the other), and `pointer-events-none`, so a card under it is still a card you can
// press. The live region is always mounted (a region that appears with its content is one a
// screen reader may not announce).
const table = usePlayTableContext()
const { entries } = usePlayAnnouncements(table.store)

function colorFor(entry: PlayLogEntry): string | undefined {
  if (entry.seat === null) return undefined
  const seat = table.store.seatById(entry.seat)
  return seat ? seatColor(seat.seat_index) : undefined
}
</script>

<template>
  <div
    class="pointer-events-none flex w-full flex-col items-center gap-1"
    aria-live="polite"
    aria-atomic="false"
    role="status"
    data-play-announcements
  >
    <p
      v-for="entry in entries"
      :key="entry.id"
      class="bg-popover text-popover-foreground animate-in fade-in slide-in-from-top-2 flex w-fit max-w-[min(32rem,100%)] items-center gap-2 rounded-lg border px-3 py-1.5 text-sm font-medium shadow-lg motion-reduce:animate-none"
    >
      <Dices class="text-primary size-4 shrink-0" aria-hidden="true" />
      <span
        v-if="entry.seat !== null"
        class="size-2 shrink-0 rounded-full"
        :style="{ backgroundColor: colorFor(entry) }"
        aria-hidden="true"
      />
      <span class="min-w-0">{{ logLine(entry, table.store.seats) }}</span>
    </p>
  </div>
</template>
