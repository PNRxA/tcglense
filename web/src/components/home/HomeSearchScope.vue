<script setup lang="ts">
import { BookOpen, Boxes, Layers, LayoutGrid, Package } from '@lucide/vue'

// What the homepage's search box answers from, under the box — both homepages show it.
const SCOPES = [
  { icon: Layers, label: 'Cards' },
  { icon: LayoutGrid, label: 'Sets' },
  { icon: Package, label: 'Sealed products' },
  { icon: Boxes, label: 'Precons' },
  { icon: BookOpen, label: 'Keywords' },
]
</script>

<template>
  <ul
    class="text-muted-foreground flex flex-wrap gap-x-6 gap-y-2 text-sm"
    aria-label="What the search covers"
  >
    <li v-for="scope in SCOPES" :key="scope.label" class="inline-flex items-center gap-1.5">
      <component :is="scope.icon" class="text-primary size-4" aria-hidden="true" />
      {{ scope.label }}
    </li>
  </ul>
</template>
