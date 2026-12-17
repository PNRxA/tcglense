<script setup lang="ts">
import type { Component } from 'vue'

// The one "nothing to show here" panel every catalog-statistics page uses — data this server
// hasn't imported (function or art tags), a catalog with nothing to count yet, a search that
// matched nothing. A deliberate, worded state rather than a grid of zeros or a blank: the icon
// and title say what is missing, the default slot says why (and what would fill it), and the
// `action` slot holds a way out (clearing a search). `compact` is for a panel standing in for one
// section of a page that otherwise rendered (less vertical padding).
withDefaults(defineProps<{ icon?: Component; title: string; compact?: boolean }>(), {
  icon: undefined,
  compact: false,
})
</script>

<template>
  <div
    class="bg-card flex flex-col items-center rounded-xl border px-6 text-center"
    :class="compact ? 'py-12' : 'py-16'"
  >
    <component
      :is="icon"
      v-if="icon"
      class="text-muted-foreground mb-3 size-8"
      aria-hidden="true"
    />
    <p class="font-medium">{{ title }}</p>
    <p v-if="$slots.default" class="text-muted-foreground mt-1 max-w-md text-sm">
      <slot />
    </p>
    <div v-if="$slots.action" class="mt-4">
      <slot name="action" />
    </div>
  </div>
</template>
