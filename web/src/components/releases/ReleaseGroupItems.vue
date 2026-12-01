<script setup lang="ts">
import { computed } from 'vue'
import ReleaseEntry from '@/components/releases/ReleaseEntry.vue'
import SaleGroup from '@/components/releases/SaleGroup.vue'
import { monthItems, type CalendarEntry } from '@/lib/releases'

// The rows of one of a month's labelled groups (Sets, or Secret Lair): its entries folded by
// `monthItems`, so the drops sharing a still-ahead sale render as one `SaleGroup` under one
// countdown and everything else as a lone `ReleaseEntry`. Markup only — the fold is
// `monthItems`', the clock is the view's (`tenseAt`, bumped when a countdown reports `started`).
// Renders its rows as siblings (no wrapper), so the group's own spacing applies to them.
const props = defineProps<{
  game: string
  entries: CalendarEntry[]
  tenseAt: number
}>()
const emit = defineEmits<{ started: [] }>()

const items = computed(() => monthItems(props.entries, props.tenseAt))
</script>

<template>
  <template v-for="item in items" :key="item.key">
    <SaleGroup
      v-if="item.kind === 'sale'"
      :game="game"
      :sale="item.sale"
      :entries="item.entries"
      :tense-at="tenseAt"
      @started="emit('started')"
    />
    <ReleaseEntry v-else :game="game" :entry="item.entry" :tense-at="tenseAt" />
  </template>
</template>
