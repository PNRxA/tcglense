<script setup lang="ts">
import { computed, toRef } from 'vue'
import SetTile from '@/components/cards/SetTile.vue'
import HomePanel from '@/components/home/HomePanel.vue'
import HomeRowsSkeleton from '@/components/home/HomeRowsSkeleton.vue'
import { useSetsQuery } from '@/composables/useCatalog'
import { newestSets } from '@/lib/homeSets'

// The newest sets already out, off the catalog's own set list.
const props = defineProps<{ game: string }>()
const SHOWN = 6
const COLUMNS = 'gap-x-4 gap-y-1 xl:grid-cols-3'
const game = toRef(props, 'game')
const query = useSetsQuery(game)
const today = new Date()
const sets = computed(() => newestSets(query.data.value?.data ?? [], today, SHOWN))
</script>

<template>
  <HomePanel
    title="Newest sets"
    :to="`/cards/${game}`"
    link-label="All sets"
    :pending="query.isPending.value"
    :error="query.isError.value && !query.data.value ? 'Couldn\'t load sets.' : null"
    @retry="query.refetch()"
  >
    <template #loading>
      <HomeRowsSkeleton :rows="SHOWN" row-class="h-13" :class="COLUMNS" />
    </template>
    <ul v-if="sets.length" class="-mx-2 grid" :class="COLUMNS">
      <li v-for="set in sets" :key="set.code" class="min-w-0">
        <SetTile :game="game" :set="set" variant="nested" />
      </li>
    </ul>
    <p v-else class="text-muted-foreground py-6 text-sm">No sets in the catalog yet.</p>
  </HomePanel>
</template>
