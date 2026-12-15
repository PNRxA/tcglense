<script setup lang="ts">
import { computed, reactive } from 'vue'
import ReleaseEntry from '@/components/releases/ReleaseEntry.vue'
import SaleGroup from '@/components/releases/SaleGroup.vue'
import { monthItems, type CalendarEntry } from '@/lib/releases'

// The rows of one of a month's labelled groups (Sets, or Secret Lair): its entries folded by
// `monthItems`, so the drops sharing a still-ahead sale render as one `SaleGroup` under one
// countdown and everything else as a lone `ReleaseEntry`. The fold is `monthItems`', the clock
// the view's (`tenseAt`, bumped when a countdown reports `started`). The one state held here is
// which rows are expanded, by entry key: a started sale regroups its drops from a `SaleGroup`
// into lone rows, remounting each `ReleaseEntry`, and a row the reader opened must stay open.
// This component survives that regroup (the view keys it by month and group kind). Keys of
// entries gone from the window just linger — bounded by the window, harmless.
// Renders its rows as siblings (no wrapper), so the group's own spacing applies to them.
const props = defineProps<{
  game: string
  entries: CalendarEntry[]
  tenseAt: number
}>()
const emit = defineEmits<{ started: [] }>()

const items = computed(() => monthItems(props.entries, props.tenseAt))

const openKeys = reactive(new Set<string>())
function setOpen(key: string, open: boolean) {
  if (open) openKeys.add(key)
  else openKeys.delete(key)
}
</script>

<template>
  <template v-for="item in items" :key="item.key">
    <SaleGroup
      v-if="item.kind === 'sale'"
      :game="game"
      :sale="item.sale"
      :entries="item.entries"
      :tense-at="tenseAt"
      :open-keys="openKeys"
      @started="emit('started')"
      @set-open="setOpen"
    />
    <ReleaseEntry
      v-else
      :game="game"
      :entry="item.entry"
      :tense-at="tenseAt"
      :expanded="openKeys.has(item.entry.key)"
      @update:expanded="setOpen(item.entry.key, $event)"
    />
  </template>
</template>
