<script setup lang="ts">
import { toRef } from 'vue'
import StatsSubpageHeader from '@/components/stats/StatsSubpageHeader.vue'
import { useStatsSubpage } from '@/composables/useStatsSubpage'

// A game's catalog statistics: the colour pie in practice.
// Public catalog data, the same for every visitor.
const props = defineProps<{ game: string }>()
const { page, gameName } = useStatsSubpage(toRef(props, 'game'), 'color-pie')
</script>

<template>
  <div class="mx-auto max-w-6xl px-4 py-10">
    <StatsSubpageHeader :game="game" :game-name="gameName" :page="page" />
  </div>
</template>
