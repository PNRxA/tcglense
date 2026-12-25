<script setup lang="ts">
import { computed, toRef } from 'vue'
import { BookCopy, Boxes, Plus } from '@lucide/vue'
import { RouterLink } from 'vue-router'
import HomeDeckTile from '@/components/home/HomeDeckTile.vue'
import HomePanel from '@/components/home/HomePanel.vue'
import { buttonVariants } from '@/components/ui/button'
import { Skeleton } from '@/components/ui/skeleton'
import { useDecksQuery } from '@/composables/useDecks'
import { preconsPath } from '@/lib/precons'

// The decks last worked on: the first few of the deck list, which the API answers newest edit
// first.
const props = defineProps<{ game: string }>()
const SHOWN = 3
const game = toRef(props, 'game')
const query = useDecksQuery(game)
const decks = computed(() => query.data.value?.data ?? [])
</script>

<template>
  <HomePanel
    title="Your decks"
    :to="`/decks/${game}`"
    :link-label="decks.length > SHOWN ? `All ${decks.length} decks` : 'All decks'"
    :pending="query.isPending.value"
    :error="query.isError.value && !query.data.value ? 'Couldn\'t load your decks.' : null"
    @retry="query.refetch()"
  >
    <template #loading>
      <div class="grid gap-3 sm:grid-cols-3" aria-hidden="true">
        <Skeleton v-for="tile in SHOWN" :key="tile" class="h-24 w-full sm:h-48" />
      </div>
    </template>

    <ul v-if="decks.length" class="grid gap-3 sm:grid-cols-3">
      <li v-for="deck in decks.slice(0, SHOWN)" :key="deck.id" class="min-w-0">
        <HomeDeckTile :deck="deck" />
      </li>
    </ul>
    <div v-else class="flex flex-1 flex-col items-start justify-center gap-4 py-4">
      <p class="text-muted-foreground flex items-center gap-2 text-sm">
        <BookCopy class="size-4 shrink-0" aria-hidden="true" />
        No decks yet. Build one, import one, or start from a precon.
      </p>
      <div class="flex flex-wrap gap-2">
        <RouterLink :to="`/decks/${game}`" :class="buttonVariants({ variant: 'outline' })">
          <Plus aria-hidden="true" />
          New deck
        </RouterLink>
        <RouterLink :to="preconsPath(game)" :class="buttonVariants({ variant: 'outline' })">
          <Boxes aria-hidden="true" />
          Browse precons
        </RouterLink>
      </div>
    </div>
  </HomePanel>
</template>
