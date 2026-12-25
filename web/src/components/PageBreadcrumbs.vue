<script setup lang="ts">
import { computed } from 'vue'
import { RouterLink } from 'vue-router'

// A page-level breadcrumb trail: each item with a `to` renders as a link, the
// final (or any `to`-less) item is the current-page terminal. A leading "Home" is not shown:
// the wordmark, the sidebar and the tab bar all link it (the JSON-LD trail keeps its own).
const props = defineProps<{ items: { label: string; to?: string }[] }>()
const shown = computed(() =>
  props.items.length > 1 && props.items[0]?.to === '/' ? props.items.slice(1) : props.items,
)
</script>

<template>
  <nav aria-label="Breadcrumb" class="text-muted-foreground mb-4 text-sm">
    <template v-for="(item, index) in shown" :key="index">
      <span v-if="index > 0" class="mx-1.5">/</span>
      <RouterLink v-if="item.to" :to="item.to" class="hover:underline">{{ item.label }}</RouterLink>
      <span v-else class="text-foreground">{{ item.label }}</span>
    </template>
  </nav>
</template>
