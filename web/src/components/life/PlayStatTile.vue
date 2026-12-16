<script setup lang="ts">
// One headline number on the play-stats page: the design system's stat row (an uppercase muted
// label over a semibold tabular value), with an optional muted line under it.
defineProps<{ label: string; value: string | number; hint?: string | null }>()
</script>

<template>
  <div class="bg-card rounded-xl border p-4 shadow-sm">
    <p class="text-muted-foreground text-xs font-medium tracking-wide uppercase">{{ label }}</p>
    <p class="mt-1 text-2xl font-semibold tabular-nums">{{ value }}</p>
    <p v-if="hint" class="text-muted-foreground mt-1 text-xs">{{ hint }}</p>
  </div>
</template>
