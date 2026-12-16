<script setup lang="ts">
import { computed } from 'vue'
import PageBreadcrumbs from '@/components/PageBreadcrumbs.vue'
import { STATS_HUB_PATH, statsPath, type StatsPage } from '@/lib/statsPages'

// The heading every `/stats/{game}/…` page opens with: the trail back to the game's stats
// landing, the page's registry title and its one-line description — the same words as its
// landing tile, so the two can't drift apart.
const props = defineProps<{ game: string; gameName: string; page: StatsPage }>()

const crumbs = computed(() => [
  { label: 'Statistics', to: STATS_HUB_PATH },
  { label: props.gameName, to: statsPath(props.game) },
  { label: props.page.title },
])
</script>

<template>
  <PageBreadcrumbs :items="crumbs" />
  <header class="mb-6 flex flex-wrap items-end justify-between gap-4">
    <div class="min-w-0">
      <h1 class="text-3xl font-semibold tracking-tight">{{ page.title }}</h1>
      <p class="text-muted-foreground mt-2 text-sm">{{ page.description }}</p>
    </div>
    <slot name="actions" />
  </header>
</template>
