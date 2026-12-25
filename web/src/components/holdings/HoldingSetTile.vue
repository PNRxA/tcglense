<script setup lang="ts">
import { CircleCheck } from '@lucide/vue'
import { RouterLink } from 'vue-router'
import type { LeadingSet } from '@/lib/holdingOverview'

// One held set as a tile: its name, how much of it is held, what that is worth, and a bar. The
// landing's strip shows it as is; the set-progress page adds the percentage (`share`) and marks a
// finished set (`complete`), in words and an icon as well as the colour.
withDefaults(
  defineProps<{ set: LeadingSet; to: string; share?: string | null; complete?: boolean }>(),
  { share: null, complete: false },
)
</script>

<template>
  <RouterLink
    :to="to"
    class="bg-card hover:bg-accent/40 focus-visible:ring-ring/50 block rounded-xl border p-3 transition-colors outline-none focus-visible:ring-3"
  >
    <span class="block truncate text-sm font-medium" :title="set.name">{{ set.name }}</span>
    <span
      class="text-muted-foreground mt-0.5 flex items-baseline justify-between gap-2 text-xs tabular-nums"
    >
      <span>
        {{ set.detail }}
        <span v-if="complete" class="text-success font-medium whitespace-nowrap">
          <CircleCheck class="ml-1 inline size-3.5 align-[-2px]" aria-hidden="true" />
          Complete
        </span>
        <template v-else-if="share"> · {{ share }}</template>
      </span>
      <span v-if="set.value" class="text-foreground font-medium">{{ set.value }}</span>
    </span>
    <span class="bg-muted mt-1.5 block h-1.5 overflow-hidden rounded-full" aria-hidden="true">
      <span
        class="block h-full rounded-full"
        :class="complete ? 'bg-success' : 'bg-primary'"
        :style="{ width: `${set.percent}%` }"
      />
    </span>
  </RouterLink>
</template>
