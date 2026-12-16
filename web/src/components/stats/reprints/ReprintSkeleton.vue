<script setup lang="ts">
import { Skeleton } from '@/components/ui/skeleton'

// The reprint watch's loading placeholder, shaped like the loaded page — four stat tiles, then
// the ranking cards two to a row — so nothing jumps when the data lands.
</script>

<template>
  <div class="space-y-6" aria-hidden="true">
    <div class="grid grid-cols-2 gap-3 lg:grid-cols-4">
      <Skeleton v-for="tile in 4" :key="tile" class="h-24 rounded-xl" />
    </div>
    <div class="grid gap-6 lg:grid-cols-2">
      <div v-for="section in 4" :key="section" class="space-y-2 rounded-xl border p-4">
        <Skeleton class="h-5 w-40" />
        <Skeleton class="h-3 w-3/4" />
        <Skeleton v-for="row in 5" :key="row" class="h-14 w-full" />
      </div>
    </div>
  </div>
</template>
