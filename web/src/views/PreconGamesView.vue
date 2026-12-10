<script setup lang="ts">
import { Boxes } from '@lucide/vue'
import GameHubGrid from '@/components/shared/GameHubGrid.vue'
import { preconsPath } from '@/lib/precons'
import { usePageMeta } from '@/lib/seo'

// The preconstructed-deck hub: pick a game, then browse the decklists it shipped. Mirrors
// CardsView / SealedGamesView / KeywordGamesView so the section reads as part of the same
// catalog rather than a one-off — same tile, same copy shape, same games registry.
//
// It exists because the nav registry expands every catalog item as "an all-games landing plus
// a row per game", and a precon *is* catalog data. Its per-game rows land in the deck section
// (`/decks/{game}/precons`), where the surface lives.
usePageMeta({
  title: 'Preconstructed decks',
  description:
    'Browse every preconstructed deck a trading-card game shipped — Commander decks, ' +
    'Planeswalker and Challenger decks, Jumpstart themes and intro packs — with full ' +
    'decklists, prices, and one-click copying into your own decks.',
  canonicalPath: '/precons',
})
</script>

<template>
  <GameHubGrid
    title="Preconstructed decks"
    intro="Pick a game to browse the decklists it shipped — ready to read, price, or copy into your own decks."
    :icon="Boxes"
    :path-for="preconsPath"
    :blurb="() => 'Commander, Planeswalker and Challenger decks, Jumpstart, Secret Lair'"
  />
</template>
