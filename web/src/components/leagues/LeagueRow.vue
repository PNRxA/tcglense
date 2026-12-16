<script setup lang="ts">
import { ChevronRight, Trophy } from '@lucide/vue'
import { RouterLink } from 'vue-router'
import type { League } from '@/lib/api'
import { isLeagueFinished, leagueSummary } from '@/lib/leagues'
import { leaguePath } from '@/lib/tools'

// One league in the list: its name, its shape, and how far through it is.
defineProps<{ league: League; game: string }>()
</script>

<template>
  <RouterLink
    :to="leaguePath(game, league.id)"
    class="bg-card hover:border-ring/60 hover:bg-accent/40 group flex items-center gap-4 rounded-xl border p-4 transition-colors"
  >
    <div class="bg-muted grid size-10 shrink-0 place-items-center rounded-lg">
      <Trophy class="size-5" aria-hidden="true" />
    </div>
    <div class="min-w-0 flex-1">
      <p class="flex items-center gap-2 font-medium">
        <span class="truncate">{{ league.name }}</span>
        <span
          v-if="isLeagueFinished(league)"
          class="bg-muted text-muted-foreground shrink-0 rounded-full px-2 py-0.5 text-xs font-medium"
        >
          Finished
        </span>
      </p>
      <p class="text-muted-foreground mt-1 text-sm">{{ leagueSummary(league) }}</p>
      <p class="text-muted-foreground mt-1 text-xs tabular-nums">
        {{ league.player_count }} {{ league.player_count === 1 ? 'player' : 'players' }} ·
        {{ league.round_count }} {{ league.round_count === 1 ? 'round' : 'rounds' }} ·
        {{ league.finished_match_count }}
        {{ league.finished_match_count === 1 ? 'game' : 'games' }} played
      </p>
    </div>
    <ChevronRight
      class="text-muted-foreground size-5 shrink-0 transition-transform group-hover:translate-x-0.5"
      aria-hidden="true"
    />
  </RouterLink>
</template>
