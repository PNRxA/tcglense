<script setup lang="ts">
import { computed, toRef } from 'vue'
import { RouterLink } from 'vue-router'
import { ChartColumn, Swords } from '@lucide/vue'
import LoadingRow from '@/components/cards/LoadingRow.vue'
import PageBreadcrumbs from '@/components/PageBreadcrumbs.vue'
import LifeSignInPrompt from '@/components/life/LifeSignInPrompt.vue'
import PlayStatsCombat from '@/components/life/PlayStatsCombat.vue'
import PlayStatsDecks from '@/components/life/PlayStatsDecks.vue'
import PlayStatsTracked from '@/components/life/PlayStatsTracked.vue'
import { useGameName } from '@/composables/useCatalog'
import { useLifePlayStats } from '@/composables/useLifePlayStats'
import { lifeDeckStatsPath, lifePath, lifePlayStatsPath, toolsPath } from '@/lib/tools'
import { usePageMeta } from '@/lib/seo'
import { useAuthStore } from '@/stores/auth'

// Your play stats across finished life-counter games. The server keeps two scopes apart — every
// game you tracked, and the seats that played your decks (the deck records' seats) — and so does
// this page: each section says which one it is.
const props = defineProps<{ game: string }>()
const game = toRef(props, 'game')

const auth = useAuthStore()
const gameName = useGameName(game)
const signedIn = computed(() => auth.isAuthenticated)

const { isPending, isError, stats, isEmpty, months, breakdowns, lossCauses, podSizes, formats } =
  useLifePlayStats(game, signedIn)

const crumbs = computed(() => [
  { label: 'Tools', to: '/tools' },
  { label: gameName.value, to: toolsPath(game.value) },
  { label: 'Life counter', to: lifePath(game.value) },
  { label: 'Play stats' },
])

usePageMeta({
  title: () => `${gameName.value} play stats`,
  canonicalPath: () => lifePlayStatsPath(game.value),
  noindex: true,
})
</script>

<template>
  <div class="mx-auto max-w-5xl px-4 py-8">
    <PageBreadcrumbs :items="crumbs" />

    <LifeSignInPrompt v-if="auth.sessionResolved && !auth.isAuthenticated" :game-name="gameName" />

    <template v-else>
      <header class="mb-8">
        <h1 class="flex items-center gap-2 text-3xl font-semibold tracking-tight">
          <ChartColumn class="size-7" aria-hidden="true" />
          Play stats
        </h1>
        <p class="text-muted-foreground mt-2">
          How your {{ gameName }} games have gone, from the games you've finished on the life
          counter.
          <RouterLink
            :to="lifeDeckStatsPath(game)"
            class="text-foreground inline-flex items-center gap-1 font-medium hover:underline"
          >
            <Swords class="size-4" aria-hidden="true" /> Deck records
          </RouterLink>
        </p>
      </header>

      <LoadingRow v-if="isPending" label="Loading stats…" />
      <p v-else-if="isError" class="text-destructive py-12">Couldn't load stats. Please retry.</p>

      <div v-else-if="isEmpty || !stats" class="bg-card rounded-xl border p-8 text-center">
        <p class="font-medium">No finished games yet</p>
        <p class="text-muted-foreground mx-auto mt-2 max-w-sm text-sm">
          Start a game on the life counter and record who won when it's over. Link players to your
          decks to see how they do.
        </p>
        <RouterLink
          :to="lifePath(game)"
          class="text-primary mt-4 inline-block text-sm font-medium hover:underline"
        >
          Go to the life counter
        </RouterLink>
      </div>

      <div v-else class="space-y-10">
        <PlayStatsTracked
          :tracked="stats.tracked"
          :months="months"
          :pod-sizes="podSizes"
          :formats="formats"
        />
        <PlayStatsDecks v-if="breakdowns" :decks="stats.your_decks" :breakdowns="breakdowns" />
        <PlayStatsCombat
          v-if="stats.your_decks.summary.games > 0"
          :combat="stats.combat"
          :loss-causes="lossCauses"
        />
      </div>
    </template>
  </div>
</template>
