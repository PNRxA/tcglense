<script setup lang="ts">
import { cn } from '@/lib/utils'

// The GroupViewToggle-style two-option segmented control used by holding landings and the
// movers panel. The first label is caller-defined; the second defaults to "All sets" but can
// be overridden (Singles / Sealed). `label` names the group for assistive tech. The parent owns what the boolean means.
const showSecond = defineModel<boolean>({ required: true })
withDefaults(defineProps<{ collectedLabel: string; secondLabel?: string; label?: string }>(), {
  secondLabel: 'All sets',
  label: undefined,
})
</script>

<template>
  <div
    class="bg-muted text-muted-foreground inline-flex shrink-0 rounded-md p-0.5 text-sm"
    role="group"
    :aria-label="label"
  >
    <button
      type="button"
      :class="
        cn(
          'min-h-10 rounded px-3 py-1.5 font-medium whitespace-nowrap transition-colors md:min-h-0',
          !showSecond ? 'bg-background text-foreground shadow-sm' : 'hover:text-foreground',
        )
      "
      :aria-pressed="!showSecond"
      @click="showSecond = false"
    >
      {{ collectedLabel }}
    </button>
    <button
      type="button"
      :class="
        cn(
          'min-h-10 rounded px-3 py-1.5 font-medium whitespace-nowrap transition-colors md:min-h-0',
          showSecond ? 'bg-background text-foreground shadow-sm' : 'hover:text-foreground',
        )
      "
      :aria-pressed="showSecond"
      @click="showSecond = true"
    >
      {{ secondLabel }}
    </button>
  </div>
</template>
