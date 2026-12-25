<script setup lang="ts">
import { Layers } from '@lucide/vue'
import GameHubGrid from '@/components/shared/GameHubGrid.vue'
import { usePageMeta } from '@/lib/seo'

// The decks hub: pick a game, then its deck shelf. Per-account — kept out of search indexes,
// like the binders hub.
usePageMeta({ title: 'Your decks', canonicalPath: '/decks', noindex: true })
</script>

<template>
  <GameHubGrid
    title="Your decks"
    intro="Pick a game to build and organise your decks."
    :icon="Layers"
    :path-for="(game) => `/decks/${game}`"
    :blurb="() => 'Decks you build, import or copy'"
  />
</template>
