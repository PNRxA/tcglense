<script setup lang="ts">
import { Skeleton } from '@/components/ui/skeleton'

// The trends page's loading placeholder, shaped like the loaded page — three stat tiles and
// the note under them, the movers card's two columns, the two breakdown tables — so nothing
// jumps when the data lands (Skeleton is reduced-motion aware).
</script>

<template>
  <div class="space-y-6" aria-hidden="true">
    <div class="space-y-3">
      <div class="grid gap-3 sm:grid-cols-3">
        <Skeleton v-for="tile in 3" :key="tile" class="h-28 rounded-xl" />
      </div>
      <Skeleton class="h-4 w-3/4" />
    </div>
    <div class="rounded-xl border p-4">
      <Skeleton class="h-5 w-40" />
      <div class="mt-4 grid gap-x-6 gap-y-4 sm:grid-cols-2">
        <div v-for="side in 2" :key="side" class="space-y-2">
          <Skeleton class="h-4 w-24" />
          <Skeleton v-for="row in 5" :key="row" class="h-14 w-full" />
        </div>
      </div>
    </div>
    <div class="grid gap-6 lg:grid-cols-2">
      <Skeleton v-for="table in 2" :key="table" class="h-56 rounded-xl" />
    </div>
  </div>
</template>
