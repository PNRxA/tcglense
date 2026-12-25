<script setup lang="ts">
import { SlidersHorizontal } from '@lucide/vue'
import { Button } from '@/components/ui/button'

// The "Filters (n)" button: the popover's trigger, and the filter column's show/hide toggle.
defineProps<{ count: number }>()
</script>

<template>
  <Button
    variant="outline"
    size="sm"
    class="gap-2"
    :aria-label="`Advanced search filters${count ? `, ${count} active` : ''}`"
  >
    <SlidersHorizontal class="size-4" aria-hidden="true" />
    <span>Filters</span>
    <span
      v-if="count"
      class="bg-primary text-primary-foreground inline-flex h-5 min-w-5 items-center justify-center rounded-full px-1 text-xs font-medium tabular-nums"
    >
      {{ count }}
    </span>
  </Button>
</template>
