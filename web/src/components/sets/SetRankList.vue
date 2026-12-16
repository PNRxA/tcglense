<script setup lang="ts">
import { computed } from 'vue'
import { RouterLink, type RouteLocationRaw } from 'vue-router'
import { countOf } from '@/lib/setStats'

// A ranked "top N" list of the set stats panel — the keywords or the artists — each name a link
// that filters the set's own grid to it, with its count and a bar scaled to the top entry.
// `total` is the exact number of distinct names the list was cut from.
const props = defineProps<{
  title: string
  items: { name: string; count: number; to: RouteLocationRaw }[]
  noun: 'card' | 'printing'
  total: number
  /** The plural for `total`, e.g. `keywords`. */
  totalNoun: string
}>()

const tallest = computed(() => Math.max(1, ...props.items.map((item) => item.count)))
</script>

<template>
  <section class="min-w-0">
    <h3 class="mb-3 text-sm font-semibold">
      {{ title }}
      <span v-if="total > items.length" class="text-muted-foreground font-normal">
        (top {{ items.length }} of {{ total.toLocaleString() }} {{ totalNoun }})
      </span>
    </h3>
    <ol class="space-y-1.5">
      <li v-for="item in items" :key="item.name">
        <div class="flex items-baseline justify-between gap-3 text-xs">
          <RouterLink
            :to="item.to"
            class="text-foreground min-w-0 truncate hover:underline"
            :title="item.name"
          >
            {{ item.name }}
          </RouterLink>
          <span class="text-muted-foreground shrink-0 tabular-nums">
            {{ countOf(item.count, noun) }}
          </span>
        </div>
        <div class="bg-muted mt-1 h-1.5 overflow-hidden rounded-full" aria-hidden="true">
          <div
            class="bg-primary/70 h-full rounded-full"
            :style="{ width: `${(item.count / tallest) * 100}%` }"
          />
        </div>
      </li>
    </ol>
  </section>
</template>
