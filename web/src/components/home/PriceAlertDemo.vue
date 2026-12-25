<script setup lang="ts">
import { BellRing, CalendarDays } from '@lucide/vue'

// Mock of the messages alerts send, for the signed-out Home. Decorative, with made-up values.
const messages = [
  {
    icon: BellRing,
    iconClass: 'bg-warning/15 text-warning',
    title: 'Smothering Tithe',
    note: '$24.80, under your $25',
  },
  {
    icon: BellRing,
    iconClass: 'bg-warning/15 text-warning',
    title: 'Draft booster box',
    note: '$131.00, over your $130',
  },
  {
    icon: CalendarDays,
    iconClass: 'bg-primary/10 text-primary',
    title: 'Lorwyn Eclipsed',
    note: 'Out tomorrow',
  },
]
</script>

<template>
  <ul class="space-y-2">
    <li
      v-for="message in messages"
      :key="message.title"
      class="bg-card flex items-center gap-3 rounded-lg border p-3"
    >
      <span
        class="flex size-8 shrink-0 items-center justify-center rounded-lg"
        :class="message.iconClass"
      >
        <component :is="message.icon" class="size-4" />
      </span>
      <span class="min-w-0">
        <span class="block truncate text-xs font-medium">{{ message.title }}</span>
        <span class="text-muted-foreground mt-0.5 block truncate text-xs">{{ message.note }}</span>
      </span>
    </li>
  </ul>
</template>
