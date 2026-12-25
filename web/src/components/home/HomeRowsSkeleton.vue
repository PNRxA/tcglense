<script setup lang="ts">
import { Skeleton } from '@/components/ui/skeleton'

// Placeholder rows for a HomePanel whose list runs in columns; the caller gives it the list's
// own grid classes and row height, so the panel keeps its size when the rows arrive.
defineProps<{ rows: number; rowClass: string }>()
</script>

<template>
  <div class="grid" aria-hidden="true">
    <Skeleton v-for="row in rows" :key="row" class="w-full" :class="rowClass" />
  </div>
</template>
