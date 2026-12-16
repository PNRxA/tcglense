<script setup lang="ts">
import { TrendingUp } from '@lucide/vue'
import GameHubGrid from '@/components/shared/GameHubGrid.vue'
import { trendsPath } from '@/lib/trends'
import { usePageMeta } from '@/lib/seo'

// The market-trends hub: pick a game, then see what's moving. Mirrors ReleaseGamesView /
// PreconGamesView so the section reads as part of the same catalog — same tile, same copy
// shape, same games registry — and because the nav registry expands every catalog item as
// "an all-games landing plus a row per game".
usePageMeta({
  title: 'Market trends',
  description:
    "What's moving in trading-card prices — the biggest card and sealed-product gainers and " +
    'losers, market breadth, and trends by rarity, price tier and set.',
  canonicalPath: '/trends',
})
</script>

<template>
  <GameHubGrid
    title="Market trends"
    intro="Pick a game to see what's moving across every priced card and sealed product — from a day to three years."
    :icon="TrendingUp"
    :path-for="trendsPath"
    :blurb="() => 'Gainers and losers, market breadth, rarity, price tier and set trends'"
  />
</template>
