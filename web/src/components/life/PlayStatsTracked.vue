<script setup lang="ts">
import type { LifeTrackedGames } from '@/lib/api'
import type { MonthBar } from '@/lib/lifePlayStats'
import { gamesLabel, secondsLabel } from '@/lib/lifePlayStats'
import GamesPerMonthChart from './GamesPerMonthChart.vue'
import PlayCountBars from './PlayCountBars.vue'
import PlayStatTile from './PlayStatTile.vue'

// "Games you tracked": every finished game, whoever sat at it — nothing here says who "you" were.
// Tracked time is what the app saw (game created → result recorded), not the clock at the table.
type CountRow = { key: string; label: string; count: number }
defineProps<{
  tracked: LifeTrackedGames
  months: MonthBar[]
  podSizes: CountRow[]
  formats: CountRow[]
}>()
</script>

<template>
  <section aria-labelledby="tracked-heading" class="space-y-4">
    <div>
      <h2 id="tracked-heading" class="text-xl font-semibold tracking-tight">Games you tracked</h2>
      <p class="text-muted-foreground mt-1 text-sm">
        Every finished game on your account, whoever was playing. Game time is tracked time — from
        creating the game to recording its result.
      </p>
    </div>

    <div class="grid grid-cols-2 gap-3 sm:grid-cols-4">
      <PlayStatTile label="Games" :value="tracked.games" />
      <PlayStatTile
        label="Average game"
        :value="secondsLabel(tracked.average_seconds)"
        :hint="
          tracked.timed_games < tracked.games ? `over ${gamesLabel(tracked.timed_games)}` : null
        "
      />
      <PlayStatTile label="Median game" :value="secondsLabel(tracked.median_seconds)" />
      <PlayStatTile label="Longest game" :value="secondsLabel(tracked.longest_seconds)" />
    </div>

    <div class="bg-card rounded-xl border p-4 shadow-sm">
      <h3 class="mb-3 text-sm font-medium">
        Games per month <span class="text-muted-foreground font-normal">(UTC)</span>
      </h3>
      <GamesPerMonthChart :bars="months" />
    </div>

    <div class="grid gap-3 sm:grid-cols-2">
      <div class="bg-card rounded-xl border p-4 shadow-sm">
        <h3 class="mb-3 text-sm font-medium">Players at the table</h3>
        <PlayCountBars :rows="podSizes" label="Games by players at the table" />
      </div>
      <div class="bg-card rounded-xl border p-4 shadow-sm">
        <h3 class="mb-3 text-sm font-medium">Formats</h3>
        <PlayCountBars :rows="formats" label="Games by format" />
      </div>
    </div>
  </section>
</template>
