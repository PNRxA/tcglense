<script setup lang="ts">
import type { Component } from 'vue'
import { Minus, Plus } from '@lucide/vue'
import { Button } from '@/components/ui/button'

// One labelled −/count/+ stepper row of OwnedCountControl's popover (collection and wish-list
// rows alike). Presentational: the parent owns the count and applies the emitted delta.
defineProps<{
  label: string
  icon?: Component | null
  value: number
  // Disabled until the authoritative holding has loaded (absolute-count saves).
  disabled: boolean
  removeLabel: string
  addLabel: string
  countLabel: string
}>()

const emit = defineEmits<{ adjust: [delta: 1 | -1] }>()
</script>

<template>
  <div class="flex items-center justify-between gap-3">
    <span class="flex items-center gap-1.5 text-sm">
      <component :is="icon" v-if="icon" class="size-3.5" aria-hidden="true" />
      {{ label }}
    </span>
    <div class="flex items-center gap-2">
      <!-- At 0 the minus is inert but stays focusable (aria-disabled + a click that
        no-ops), not natively `disabled` — so decrementing the last copy while
        keyboard-focused here doesn't drop focus out of the non-modal popover. -->
      <Button
        variant="outline"
        size="icon"
        :disabled="disabled"
        :aria-disabled="value <= 0"
        :class="{ 'pointer-events-none opacity-50': value <= 0 }"
        :aria-label="removeLabel"
        @click="emit('adjust', -1)"
      >
        <Minus />
      </Button>
      <span
        class="w-8 text-center text-sm font-medium tabular-nums"
        aria-live="polite"
        aria-atomic="true"
        :aria-label="countLabel"
        >{{ value }}</span
      >
      <Button
        variant="outline"
        size="icon"
        :disabled="disabled"
        :aria-label="addLabel"
        @click="emit('adjust', 1)"
      >
        <Plus />
      </Button>
    </div>
  </div>
</template>
