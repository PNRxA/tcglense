<script setup lang="ts">
import { RouterLink } from 'vue-router'
import { STATS_HUB_PATH } from '@/lib/statsPages'

// The soft-404 body every catalog-statistics page shows for a game the catalog doesn't have.
defineProps<{ game: string }>()
</script>

<template>
  <p class="text-muted-foreground py-12">
    There's no game called “{{ game }}” in the catalog.
    <RouterLink :to="STATS_HUB_PATH" class="text-foreground underline">Pick a game</RouterLink>.
  </p>
</template>
