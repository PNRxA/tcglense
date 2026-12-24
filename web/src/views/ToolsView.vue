<script setup lang="ts">
import { computed } from 'vue'
import { RouterLink } from 'vue-router'
import PageHeader from '@/components/PageHeader.vue'
import LoadingRow from '@/components/cards/LoadingRow.vue'
import ToolTileGrid from '@/components/tools/ToolTileGrid.vue'
import { useGamesQuery } from '@/composables/useCatalog'
import { toolsFor, toolsPath } from '@/lib/tools'
import { usePageMeta } from '@/lib/seo'

// The tools hub: every game's play aids, grouped by game. Only games that actually have a tool
// are listed: a heading over an empty group would be a dead end.
usePageMeta({
  title: 'Trading card game tools',
  description:
    'Play aids for your games — a life counter that tracks life totals, keeps the ' +
    'gain/loss history, and builds a win record for your decks.',
  canonicalPath: '/tools',
})

const { data, isPending, isError } = useGamesQuery()
const games = computed(() =>
  (data.value?.data ?? [])
    .map((game) => ({ ...game, tools: toolsFor(game.id) }))
    .filter((game) => game.tools.length > 0),
)
</script>

<template>
  <div class="mx-auto max-w-page px-4 pt-6 pb-10">
    <PageHeader title="Tools">Play aids that live alongside the catalog.</PageHeader>

    <LoadingRow v-if="isPending" label="Loading games…" />
    <p v-else-if="isError" class="text-destructive py-12">Couldn't load games. Please retry.</p>

    <!-- Each game's tools right here: with a tile per game instead, a one-game site would open on
         a single tile whose only content is one more click. -->
    <div v-else-if="games.length" class="space-y-8">
      <section v-for="game in games" :key="game.id" :aria-labelledby="`tools-${game.id}`">
        <h2 :id="`tools-${game.id}`" class="mb-3 text-lg font-semibold">
          <RouterLink :to="toolsPath(game.id)" class="hover:underline">{{ game.name }}</RouterLink>
        </h2>
        <ToolTileGrid :game="game.id" :tools="game.tools" />
      </section>
    </div>

    <p v-else class="text-muted-foreground py-12">No tools available yet.</p>
  </div>
</template>
