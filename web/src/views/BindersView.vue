<script setup lang="ts">
import { NotebookTabs } from '@lucide/vue'
import GameHubGrid from '@/components/shared/GameHubGrid.vue'
import { usePageMeta } from '@/lib/seo'

// The binders hub: pick a game, then its shelf of binders. Per-account — kept out of search
// indexes, like the decks hub.
usePageMeta({ title: 'Your binders', canonicalPath: '/binders', noindex: true })
</script>

<template>
  <GameHubGrid
    title="Your binders"
    intro="Pick a game to lay your cards out in binders — pages of your collection, or a standalone list to share."
    :icon="NotebookTabs"
    :path-for="(game) => `/binders/${game}`"
    :blurb="() => 'Binders of your cards, page by page'"
  />
</template>
