<script setup lang="ts">
import { Skeleton } from '@/components/ui/skeleton'

// The precon stats page's loading placeholder, shaped like the loaded page — four summary tiles,
// the staples and per-year cards side by side, the identity grid, the value card — so nothing
// jumps when the data lands (Skeleton is reduced-motion aware).
</script>

<template>
  <div class="space-y-6" aria-hidden="true">
    <div class="grid grid-cols-2 gap-3 lg:grid-cols-4">
      <Skeleton v-for="tile in 4" :key="tile" class="h-24 rounded-xl" />
    </div>
    <div class="grid gap-6 lg:grid-cols-2">
      <div v-for="card in 2" :key="card" class="space-y-3 rounded-xl border p-4">
        <Skeleton class="h-5 w-48" />
        <Skeleton class="h-3 w-3/4" />
        <Skeleton v-for="row in 5" :key="row" class="h-12 w-full" />
      </div>
    </div>
    <Skeleton class="h-64 rounded-xl" />
    <Skeleton class="h-72 rounded-xl" />
  </div>
</template>
