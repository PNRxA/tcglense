<script setup lang="ts">
import { computed, toRef } from 'vue'
import { ChevronRight } from '@lucide/vue'
import { RouterLink } from 'vue-router'
import PageBreadcrumbs from '@/components/PageBreadcrumbs.vue'
import StatsUnknownGame from '@/components/stats/StatsUnknownGame.vue'
import { useGameName, useUnknownGame } from '@/composables/useCatalog'
import { STATS_HUB_PATH, STATS_PAGES, statsPath } from '@/lib/statsPages'
import { usePageMeta } from '@/lib/seo'

// One game's catalog-statistics landing: a tile per page in the `lib/statsPages.ts` registry,
// so a new stats page is a data entry rather than an edit here. The page has no data query of
// its own, so a game the catalog doesn't have is caught from the games registry instead — a
// soft 404 (`noindex`, no canonical, no tiles), as the release calendar does.
const props = defineProps<{ game: string }>()
const game = toRef(props, 'game')
const gameName = useGameName(game)
const unknownGame = useUnknownGame(game)

const crumbs = computed(() => [
  { label: 'Statistics', to: STATS_HUB_PATH },
  { label: gameName.value },
])

usePageMeta({
  title: () => `${gameName.value} statistics`,
  description: () =>
    `The ${gameName.value} catalog by the numbers — how the game has grown over time, its ` +
    'record holders, the colour pie in practice, every function and art tag, reprints, ' +
    'artists, preconstructed decks and the Commander landscape.',
  canonicalPath: () => (unknownGame.value ? null : statsPath(game.value)),
  noindex: unknownGame,
})
</script>

<template>
  <div class="mx-auto max-w-page px-4 pt-6 pb-10">
    <PageBreadcrumbs :items="crumbs" />
    <header class="mb-5">
      <h1 class="text-2xl font-semibold tracking-tight sm:text-3xl">{{ gameName }} statistics</h1>
      <p class="text-muted-foreground mt-1 text-sm">The whole catalog by the numbers.</p>
    </header>

    <StatsUnknownGame v-if="unknownGame" :game="game" />
    <div v-else class="grid gap-4 sm:grid-cols-2 xl:grid-cols-3">
      <RouterLink
        v-for="page in STATS_PAGES"
        :key="page.key"
        :to="page.to(game)"
        :data-stats-page="page.key"
        class="bg-card hover:border-ring/60 hover:bg-accent/40 group flex items-center gap-4 rounded-xl border p-5 transition-colors"
      >
        <div class="bg-muted flex size-12 shrink-0 items-center justify-center rounded-lg">
          <component :is="page.icon" class="size-6" aria-hidden="true" />
        </div>
        <div class="min-w-0 flex-1">
          <p class="font-medium">{{ page.title }}</p>
          <p class="text-muted-foreground mt-1 text-sm">{{ page.description }}</p>
        </div>
        <ChevronRight
          class="text-muted-foreground size-5 shrink-0 transition-transform group-hover:translate-x-0.5"
          aria-hidden="true"
        />
      </RouterLink>
    </div>
  </div>
</template>
