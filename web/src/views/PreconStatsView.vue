<script setup lang="ts">
// Placeholder for the precon catalog stats page (`GET /api/games/{game}/stats/precons`): the
// route and its head wording exist so the API's route mirror and server-rendered head agree
// with the SPA; the page body is still to be built.
import { toRef } from 'vue'
import { useGameName, useUnknownGame } from '@/composables/useCatalog'
import { pageMetaOptions, preconStatsPageMeta } from '@/lib/pageMeta'
import { usePageMeta } from '@/lib/seo'

const props = defineProps<{ game: string }>()
const game = toRef(props, 'game')
const gameName = useGameName(game)
const unknownGame = useUnknownGame(game)

usePageMeta(
  pageMetaOptions(() => preconStatsPageMeta(game.value, gameName.value, unknownGame.value)),
)
</script>

<template>
  <section class="mx-auto max-w-6xl px-4 py-6">
    <h1 class="text-2xl font-semibold">Preconstructed deck stats — {{ gameName }}</h1>
  </section>
</template>
