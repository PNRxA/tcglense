<script setup lang="ts">
import { Scale } from '@lucide/vue'
import GameHubGrid from '@/components/shared/GameHubGrid.vue'
import { rulesPath } from '@/lib/rules'
import { usePageMeta } from '@/lib/seo'

// The Comprehensive Rules hub: pick a game, then browse or search its rulebook. The same
// all-games landing every catalog section opens on (GameHubGrid), because the nav registry
// expands each item as "an all-games landing plus a row per game".
usePageMeta({
  title: 'Trading card game Comprehensive Rules',
  description:
    'Browse and search the Comprehensive Rules of trading card games — every section, rule ' +
    'and subrule, with the glossary, linked by number.',
  canonicalPath: '/rules',
})
</script>

<template>
  <GameHubGrid
    title="Comprehensive Rules"
    intro="Pick a game to browse its full rulebook or search it for the rule you need."
    :icon="Scale"
    :path-for="rulesPath"
    :blurb="() => 'Every section, rule and subrule, plus the glossary'"
  />
</template>
