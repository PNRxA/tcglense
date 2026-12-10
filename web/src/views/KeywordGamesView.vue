<script setup lang="ts">
import { BookOpen } from '@lucide/vue'
import GameHubGrid from '@/components/shared/GameHubGrid.vue'
import { glossaryPath } from '@/lib/keywords'
import { usePageMeta } from '@/lib/seo'

// The glossary hub: pick a game, then browse its rules keywords. Mirrors CardsView and
// SealedGamesView so the section reads as part of the same catalog rather than a
// one-off — same tile, same copy shape, same games registry.
usePageMeta({
  title: 'Trading card game keyword glossaries',
  description:
    'Look up what any trading-card keyword does — every keyword ability, keyword action ' +
    'and ability word explained, with the cards that use it.',
  canonicalPath: '/keywords',
})
</script>

<template>
  <GameHubGrid
    title="Keyword glossary"
    intro="Pick a game to look up what the words on its cards actually do."
    :icon="BookOpen"
    :path-for="glossaryPath"
    :blurb="() => 'Abilities, actions and ability words'"
  />
</template>
