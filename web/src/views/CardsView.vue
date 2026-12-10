<script setup lang="ts">
import { Library } from '@lucide/vue'
import GameHubGrid from '@/components/shared/GameHubGrid.vue'
import { usePageMeta } from '@/lib/seo'

usePageMeta({
  title: 'Browse trading card games',
  description:
    'Browse the trading card games tracked on TCGLense and explore their sets, cards, and prices.',
  canonicalPath: '/cards',
})
</script>

<template>
  <GameHubGrid
    title="Browse cards"
    intro="Pick a game to explore its sets and cards."
    :icon="Library"
    :path-for="(id) => `/cards/${id}`"
    :blurb="(game) => `Data by ${game.data_source}`"
  />
</template>
