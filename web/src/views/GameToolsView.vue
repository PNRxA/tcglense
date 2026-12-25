<script setup lang="ts">
import { computed, toRef } from 'vue'
import PageBreadcrumbs from '@/components/PageBreadcrumbs.vue'
import PageHeader from '@/components/PageHeader.vue'
import ToolTileGrid from '@/components/tools/ToolTileGrid.vue'
import { useGameName } from '@/composables/useCatalog'
import { toolsFor, toolsPath } from '@/lib/tools'
import { usePageMeta } from '@/lib/seo'

// One game's tools. Driven by the `lib/tools.ts` registry, so a second tool is a data entry
// rather than a page edit — and a one-tool index still reads native, since the tile grid is the
// same one the catalog landings use.
const props = defineProps<{ game: string }>()
const game = toRef(props, 'game')

const gameName = useGameName(game)
const tools = computed(() => toolsFor(game.value))

const crumbs = computed(() => [{ label: 'Tools', to: '/tools' }, { label: gameName.value }])

usePageMeta({
  title: () => `${gameName.value} tools`,
  description: () =>
    `Play aids for ${gameName.value} — count life at the table, keep each game's ` +
    'history, and see how your decks are doing.',
  canonicalPath: () => toolsPath(game.value),
})
</script>

<template>
  <div class="mx-auto max-w-page px-4 pt-6 pb-10">
    <PageBreadcrumbs :items="crumbs" />
    <PageHeader :title="`${gameName} tools`">Play aids for use at the table.</PageHeader>

    <ToolTileGrid v-if="tools.length" :game="game" :tools="tools" />
    <p v-else class="text-muted-foreground py-12">No tools for {{ gameName }} yet.</p>

    <p v-if="tools.length" class="text-muted-foreground mt-6 text-sm">More tools are on the way.</p>
  </div>
</template>
