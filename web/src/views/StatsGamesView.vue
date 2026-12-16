<script setup lang="ts">
import { ChartColumn } from '@lucide/vue'
import GameHubGrid from '@/components/shared/GameHubGrid.vue'
import { STATS_HUB_PATH, statsPath } from '@/lib/statsPages'
import { usePageMeta } from '@/lib/seo'

// The catalog-statistics hub: pick a game, then its stats pages. The same tile, copy shape and
// games registry as the other catalog hubs (TrendGamesView, ReleaseGamesView), because the nav
// registry expands every catalog item as "an all-games landing plus a row per game".
usePageMeta({
  title: 'Statistics',
  description:
    'The trading-card catalog by the numbers — how each game has grown over time, its record ' +
    'holders, how the colour pie plays out in the cards, and every function and art tag.',
  canonicalPath: STATS_HUB_PATH,
})
</script>

<template>
  <GameHubGrid
    title="Statistics"
    intro="Pick a game to explore its whole catalog by the numbers."
    :icon="ChartColumn"
    :path-for="statsPath"
    :blurb="() => 'The game over time, records, the colour pie and the function-tag vocabulary'"
  />
</template>
