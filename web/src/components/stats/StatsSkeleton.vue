<script setup lang="ts">
import { Skeleton } from '@/components/ui/skeleton'

// A catalog-statistics page's loading placeholder: a grid of section cards the size of the
// loaded ones, so nothing jumps when the data lands (Skeleton is reduced-motion aware).
withDefaults(defineProps<{ cards?: number }>(), { cards: 4 })
</script>

<template>
  <div class="grid gap-6 lg:grid-cols-2" aria-hidden="true">
    <div v-for="card in cards" :key="card" class="space-y-3 rounded-xl border p-4">
      <Skeleton class="h-5 w-48" />
      <Skeleton class="h-4 w-3/4" />
      <Skeleton class="h-52 w-full" />
    </div>
  </div>
</template>
