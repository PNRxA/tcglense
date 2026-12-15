<script setup lang="ts">
import SegmentedToggle from '@/components/shared/SegmentedToggle.vue'
import { BINDER_SORT_OPTIONS, type BinderSort } from '@/lib/binder'

// The binder's controls row: the Set / Colour order toggle, then whatever actions the surface
// adds in the default slot (the owner's Share menu, a public binder's copy-link button).
const sort = defineModel<BinderSort>('sort', { required: true })
</script>

<template>
  <div class="mb-4 flex flex-wrap items-center justify-between gap-3">
    <div class="flex items-center gap-2">
      <span class="text-muted-foreground text-xs font-medium tracking-wide uppercase">Order</span>
      <SegmentedToggle v-model="sort" :options="BINDER_SORT_OPTIONS" label="Binder order" />
    </div>
    <div class="flex items-center gap-2">
      <slot />
    </div>
  </div>
</template>
