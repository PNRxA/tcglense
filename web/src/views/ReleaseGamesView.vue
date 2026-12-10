<script setup lang="ts">
import { CalendarDays } from '@lucide/vue'
import GameHubGrid from '@/components/shared/GameHubGrid.vue'
import { releasesPath } from '@/lib/releases'
import { usePageMeta } from '@/lib/seo'

// The release-calendar hub: pick a game, then see what's releasing. Mirrors CardsView /
// SealedGamesView / PreconGamesView so the section reads as part of the same catalog — same
// tile, same copy shape, same games registry — and because the nav registry expands every
// catalog item as "an all-games landing plus a row per game".
usePageMeta({
  title: 'Release calendar',
  description:
    'Upcoming and recent trading-card game releases by month — sets, Secret Lair drops, ' +
    'preconstructed decks and sealed products — with release dates and a day-before heads-up.',
  canonicalPath: '/releases',
})
</script>

<template>
  <GameHubGrid
    title="Release calendar"
    intro="Pick a game to see what's coming and what just landed — sets, Secret Lair drops, decks and sealed products, month by month."
    :icon="CalendarDays"
    :path-for="releasesPath"
    :blurb="() => 'Sets, Secret Lair drops, preconstructed decks, sealed products'"
  />
</template>
