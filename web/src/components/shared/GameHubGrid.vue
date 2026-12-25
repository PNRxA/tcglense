<script setup lang="ts">
import { computed, type Component } from 'vue'
import { ChevronRight } from '@lucide/vue'
import { RouterLink } from 'vue-router'
import LoadingRow from '@/components/cards/LoadingRow.vue'
import BrowseHeader from '@/components/cards/BrowseHeader.vue'
import { useGamesQuery } from '@/composables/useCatalog'
import { useNav } from '@/composables/useNav'
import type { Game } from '@/lib/api'

// The all-games hub every game-scoped catalog section opens on: a heading, one line of copy,
// and a tile per game from the games registry — because the nav registry expands each
// catalog item as "an all-games landing plus a row per game". The hub views own their head
// tags and pass the per-section bits (icon, path, tile blurb) in; this owns the markup, so
// the hubs can't drift apart tile by tile.
//
// With one game there is nothing to pick: its tile takes the row, and the rest of the section's
// group for that game (the nav registry's own rows) follows, so the page still leads somewhere.
const props = defineProps<{
  title: string
  intro: string
  icon: Component
  /** The game's page in this section. */
  pathFor: (gameId: string) => string
  /** The tile's third line: what the section holds for a game. */
  blurb: (game: Game) => string
}>()

const { data, isPending, isError } = useGamesQuery()
const games = computed(() => data.value?.data ?? [])
const onlyGame = computed(() => (games.value.length === 1 ? games.value[0] : undefined))

const { roots } = useNav()
const siblings = computed(() => {
  const game = onlyGame.value
  if (!game) return []
  const here = props.pathFor(game.id)
  for (const root of roots.value) {
    if (root.kind !== 'menu') continue
    for (const group of root.groups) {
      const links = group.sections.find((section) => section.game.id === game.id)?.links ?? []
      if (links.some((link) => link.to === here)) {
        return links.filter((link) => link.to !== here)
      }
    }
  }
  return []
})
</script>

<template>
  <div class="mx-auto max-w-page px-4 pt-6 pb-10">
    <BrowseHeader :title="title" class="mb-5">{{ intro }}</BrowseHeader>

    <LoadingRow v-if="isPending" label="Loading games…" />
    <p v-else-if="isError" class="text-destructive py-12">Couldn't load games. Please retry.</p>

    <template v-else>
      <div class="grid grid-cols-1 gap-4" :class="onlyGame ? '' : 'sm:grid-cols-2 xl:grid-cols-3'">
        <RouterLink
          v-for="game in games"
          :key="game.id"
          :to="pathFor(game.id)"
          class="bg-card hover:border-ring/60 hover:bg-accent/40 group flex items-center gap-4 rounded-xl border p-5 transition-colors"
          :class="onlyGame ? 'sm:gap-6 sm:p-8' : ''"
        >
          <div
            class="bg-muted flex size-12 shrink-0 items-center justify-center rounded-lg"
            :class="onlyGame ? 'sm:size-16' : ''"
          >
            <component :is="icon" class="size-6" :class="onlyGame ? 'sm:size-8' : ''" />
          </div>
          <div class="min-w-0 flex-1">
            <p class="font-medium" :class="onlyGame ? 'font-heading sm:text-xl' : ''">
              {{ game.name }}
            </p>
            <p class="text-muted-foreground truncate text-sm">{{ game.publisher }}</p>
            <p class="text-muted-foreground mt-1 text-xs" :class="onlyGame ? 'sm:text-sm' : ''">
              {{ blurb(game) }}
            </p>
          </div>
          <ChevronRight
            class="text-muted-foreground size-5 shrink-0 transition-transform group-hover:translate-x-0.5"
          />
        </RouterLink>
      </div>

      <nav v-if="onlyGame && siblings.length" :aria-label="`More in ${onlyGame.name}`" class="mt-8">
        <h2 class="mb-3 text-lg font-semibold tracking-tight">More in {{ onlyGame.name }}</h2>
        <ul class="grid gap-3 sm:grid-cols-2 xl:grid-cols-4">
          <li v-for="link in siblings" :key="link.to">
            <RouterLink
              :to="link.to"
              class="bg-card hover:border-ring/60 hover:bg-accent/40 flex min-h-14 items-center gap-3 rounded-xl border px-4 py-3 text-sm font-medium transition-colors"
            >
              <component
                :is="link.icon"
                class="text-muted-foreground size-5 shrink-0"
                aria-hidden="true"
              />
              {{ link.label }}
            </RouterLink>
          </li>
        </ul>
      </nav>
    </template>
  </div>
</template>
