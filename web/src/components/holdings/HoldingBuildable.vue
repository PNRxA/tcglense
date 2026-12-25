<script setup lang="ts">
import { computed, ref, toRef } from 'vue'
import { ArrowRight } from '@lucide/vue'
import { RouterLink } from 'vue-router'
import PreconBuildableLine from '@/components/decks/PreconBuildableLine.vue'
import PreconTile from '@/components/decks/PreconTile.vue'
import { Button, buttonVariants } from '@/components/ui/button'
import { Skeleton } from '@/components/ui/skeleton'
import { useBuildablePreconsQuery } from '@/composables/useBuildablePrecons'
import type { BuildableSort } from '@/lib/api'
import { BUILDABLE_RULES_NOTE } from '@/lib/buildablePrecons'
import { buildablePreconsLocation } from '@/lib/precons'

// "What can I build?" on the collection landing: the first few decks of the precon browse's
// "closest to complete" ranking, in the browse's own tiles, with the whole ranking a link away.
const props = defineProps<{
  game: string
  /** Whether the section is showing: closed, it draws and fetches nothing. */
  open: boolean
  /** Hold the read until the landing knows something is held. */
  waiting?: boolean
}>()
const SHOWN = 6
const game = toRef(props, 'game')
const query = useBuildablePreconsQuery(game, {
  page: ref(1),
  query: ref(''),
  set: ref(''),
  type: ref(''),
  sort: ref<BuildableSort>('share'),
  pageSize: SHOWN,
  enabled: computed(() => props.open && !props.waiting),
})
// A deck none of whose cards are owned isn't something the reader can nearly build.
const rows = computed(() => (query.data.value?.data ?? []).filter((row) => row.share > 0))

// One column on a phone, where six tiles would bury the page.
const GRID = 'grid gap-3 sm:grid-cols-2 xl:grid-cols-3 max-sm:*:nth-[n+5]:hidden'
</script>

<template>
  <div v-if="open">
    <div v-if="query.isPending.value" :class="GRID" aria-hidden="true">
      <Skeleton v-for="tile in SHOWN" :key="tile" class="h-56 rounded-lg" />
    </div>
    <div
      v-else-if="query.isError.value && !query.data.value"
      role="alert"
      class="flex flex-wrap items-center gap-3 py-6 text-sm"
    >
      <p class="text-muted-foreground">Couldn't rank the decks against your collection.</p>
      <Button variant="outline" class="h-11 md:h-9" @click="query.refetch()">Try again</Button>
    </div>
    <ul v-else-if="rows.length" :class="GRID">
      <li v-for="row in rows" :key="row.precon.slug" class="grid min-w-0">
        <PreconTile :precon="row.precon" :game="game">
          <PreconBuildableLine :row="row" />
        </PreconTile>
      </li>
    </ul>
    <p v-else class="text-muted-foreground py-6 text-sm">
      You don't own cards from any preconstructed deck yet.
    </p>
    <div class="mt-4 flex flex-wrap items-center justify-between gap-x-6 gap-y-3">
      <p class="text-muted-foreground max-w-prose text-xs">{{ BUILDABLE_RULES_NOTE }}</p>
      <RouterLink
        :to="buildablePreconsLocation(game)"
        class="h-11 md:h-9"
        :class="buttonVariants({ variant: 'outline' })"
      >
        See all ranked decks
        <ArrowRight aria-hidden="true" />
      </RouterLink>
    </div>
  </div>
</template>
