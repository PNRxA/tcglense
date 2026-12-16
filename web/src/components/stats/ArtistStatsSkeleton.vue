<script setup lang="ts">
import { Skeleton } from '@/components/ui/skeleton'

// The artist-stats page's loading placeholder, shaped like the loaded page — four tiles, the
// leaderboard's rows, the two tag lists — so nothing jumps when the data lands.
</script>

<template>
  <div class="space-y-6" aria-hidden="true">
    <div class="grid grid-cols-2 gap-3 lg:grid-cols-4">
      <Skeleton v-for="tile in 4" :key="tile" class="h-24 rounded-xl" />
    </div>
    <div class="space-y-2 rounded-xl border p-4">
      <Skeleton class="h-5 w-40" />
      <Skeleton v-for="row in 8" :key="row" class="h-16 w-full" />
    </div>
    <div class="grid gap-6 lg:grid-cols-2">
      <Skeleton v-for="list in 2" :key="list" class="h-72 rounded-xl" />
    </div>
  </div>
</template>
