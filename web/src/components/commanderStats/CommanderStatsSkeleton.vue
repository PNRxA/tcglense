<script setup lang="ts">
import { Skeleton } from '@/components/ui/skeleton'

// The commander landscape's loading placeholder, shaped like the loaded page — the stat tiles,
// the identity card beside the growth + popular column, then the combos and Game Changers
// cards — so nothing jumps when the data lands (Skeleton is reduced-motion aware).
</script>

<template>
  <div class="space-y-6" aria-hidden="true">
    <div class="grid gap-3 sm:grid-cols-3">
      <Skeleton v-for="tile in 3" :key="tile" class="h-24 rounded-xl" />
    </div>
    <div class="grid gap-6 lg:grid-cols-[minmax(0,3fr)_minmax(0,2fr)]">
      <Skeleton class="h-96 rounded-xl" />
      <div class="space-y-6">
        <Skeleton class="h-44 rounded-xl" />
        <Skeleton class="h-48 rounded-xl" />
      </div>
    </div>
    <Skeleton class="h-64 rounded-xl" />
  </div>
</template>
