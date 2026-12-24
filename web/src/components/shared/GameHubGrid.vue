<script setup lang="ts">
import type { Component } from 'vue'
import { ChevronRight } from '@lucide/vue'
import { RouterLink } from 'vue-router'
import LoadingRow from '@/components/cards/LoadingRow.vue'
import { useGamesQuery } from '@/composables/useCatalog'
import type { Game } from '@/lib/api'

// The all-games hub every game-scoped catalog section opens on: a heading, one line of copy,
// and a tile per game from the games registry — because the nav registry expands each
// catalog item as "an all-games landing plus a row per game". The hub views own their head
// tags and pass the per-section bits (icon, path, tile blurb) in; this owns the markup, so
// the hubs can't drift apart tile by tile.
defineProps<{
  title: string
  intro: string
  icon: Component
  /** The game's page in this section. */
  pathFor: (gameId: string) => string
  /** The tile's third line: what the section holds for a game. */
  blurb: (game: Game) => string
}>()

const { data, isPending, isError } = useGamesQuery()
</script>

<template>
  <div class="mx-auto max-w-page px-4 py-12">
    <header class="mb-8">
      <h1 class="text-3xl font-semibold tracking-tight">{{ title }}</h1>
      <p class="text-muted-foreground mt-2">{{ intro }}</p>
    </header>

    <LoadingRow v-if="isPending" label="Loading games…" />
    <p v-else-if="isError" class="text-destructive py-12">Couldn't load games. Please retry.</p>

    <div v-else class="grid gap-4 sm:grid-cols-2 lg:grid-cols-3">
      <RouterLink
        v-for="game in data?.data ?? []"
        :key="game.id"
        :to="pathFor(game.id)"
        class="bg-card hover:border-ring/60 hover:bg-accent/40 group flex items-center gap-4 rounded-xl border p-5 transition-colors"
      >
        <div class="bg-muted flex size-12 shrink-0 items-center justify-center rounded-lg">
          <component :is="icon" class="size-6" />
        </div>
        <div class="min-w-0 flex-1">
          <p class="font-medium">{{ game.name }}</p>
          <p class="text-muted-foreground truncate text-sm">{{ game.publisher }}</p>
          <p class="text-muted-foreground mt-1 text-xs">{{ blurb(game) }}</p>
        </div>
        <ChevronRight
          class="text-muted-foreground size-5 transition-transform group-hover:translate-x-0.5"
        />
      </RouterLink>
    </div>
  </div>
</template>
