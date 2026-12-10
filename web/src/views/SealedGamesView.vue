<script setup lang="ts">
import { Package } from '@lucide/vue'
import GameHubGrid from '@/components/shared/GameHubGrid.vue'
import { usePageMeta } from '@/lib/seo'

// The sealed-products landing (/sealed): pick a game to browse its sealed products.
// Mirrors CardsView's game-picker grid, one tier up from SealedBrowseView.
usePageMeta({
  title: 'Sealed products',
  description:
    'Browse sealed trading-card products — booster boxes, bundles and decks — with ' +
    'current prices and price history on TCGLense.',
  canonicalPath: '/sealed',
})
</script>

<template>
  <GameHubGrid
    title="Sealed products"
    intro="Pick a game to browse its sealed products."
    :icon="Package"
    :path-for="(id) => `/sealed/${id}`"
    :blurb="(game) => `Data by ${game.data_source}`"
  />
</template>
