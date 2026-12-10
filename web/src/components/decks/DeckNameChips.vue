<script setup lang="ts">
import { RouterLink } from 'vue-router'

// The small deck-name chips under a card on the deck-wide lists — which of your decks want it
// (the cards-needed page) or run it (the shared-cards page), each linking to the deck. A
// `quantity` adds the deck's copies ("Goblins ×2"), which the shared page needs to show how
// the copies split.
defineProps<{
  game: string
  decks: readonly { id: number; name: string; quantity?: number }[]
}>()
</script>

<template>
  <div class="mt-1 flex flex-wrap gap-1">
    <RouterLink
      v-for="deck in decks"
      :key="deck.id"
      :to="`/decks/${game}/${deck.id}`"
      class="bg-muted text-muted-foreground hover:text-foreground max-w-full truncate rounded px-1.5 py-0.5 text-xs"
      :title="deck.quantity === undefined ? deck.name : `${deck.name} runs ${deck.quantity}`"
    >
      {{ deck.name
      }}<span v-if="deck.quantity !== undefined" class="tabular-nums"> ×{{ deck.quantity }}</span>
    </RouterLink>
  </div>
</template>
