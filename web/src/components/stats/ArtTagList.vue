<script setup lang="ts">
import { RouterLink } from 'vue-router'
import type { ArtTagRow } from '@/lib/api'
import { artTagCardsQuery, cardSearchLink, formatShare } from '@/lib/artistStats'

// One ranked list of art tags — the common subjects or the broad categories — each a card
// search for the art it names, with its artwork count and a bar of its share of tagged art
// (one hue: a magnitude, not a category). The bar is scaled to the list's own top share so
// the differences read; the percent beside it is the absolute figure.
const props = defineProps<{
  game: string
  title: string
  description: string
  tags: readonly ArtTagRow[]
  showNested?: boolean
}>()

const top = () => Math.max(...props.tags.map((t) => t.share), 0)
const width = (share: number) => {
  const max = top()
  return max > 0 ? `${Math.max(2, (share / max) * 100)}%` : '0%'
}
</script>

<template>
  <section class="bg-card min-w-0 rounded-xl border p-4 shadow-sm">
    <h2 class="text-base font-semibold">{{ title }}</h2>
    <p class="text-muted-foreground mt-0.5 text-xs">{{ description }}</p>
    <ol v-if="tags.length" class="mt-3 space-y-1">
      <li v-for="tag in tags" :key="tag.slug">
        <RouterLink
          :to="cardSearchLink(game, artTagCardsQuery(tag.slug))"
          class="group hover:bg-muted/50 -mx-2 block rounded-md px-2 py-1"
        >
          <div class="flex items-baseline justify-between gap-3 text-sm">
            <span class="min-w-0 truncate font-medium group-hover:underline">
              {{ tag.label }}
              <span
                v-if="showNested && tag.nested"
                class="text-muted-foreground text-xs font-normal"
              >
                · {{ tag.nested }} nested
              </span>
            </span>
            <span class="text-muted-foreground shrink-0 text-xs tabular-nums">
              {{ tag.artworks.toLocaleString() }} · {{ formatShare(tag.share) }}
            </span>
          </div>
          <div class="bg-muted mt-1 h-1.5 overflow-hidden rounded-full" aria-hidden="true">
            <div class="bg-primary/70 h-full rounded-full" :style="{ width: width(tag.share) }" />
          </div>
        </RouterLink>
      </li>
    </ol>
    <p v-else class="text-muted-foreground mt-3 text-sm">No tags to show.</p>
  </section>
</template>
