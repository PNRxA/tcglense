<script setup lang="ts">
import { computed } from 'vue'
import { X } from '@lucide/vue'
import { Button } from '@/components/ui/button'
import { ToggleGroup, ToggleGroupItem } from '@/components/ui/toggle-group'
import { movePrompt, SHIFT_PROMPT, type BinderMoveMode } from '@/lib/binderArrange'

// The line over the binder while a landing spot is being picked for one pocket: a card picked
// up with "Move…" (with the Swap | Insert toggle — the mode is remembered, and a drag obeys it
// too) or "Shift from here…". Says what a click does, and cancels (as Escape does).
const props = defineProps<{ kind: 'move' | 'shift' }>()
const mode = defineModel<BinderMoveMode>('mode', { default: 'swap' })
const emit = defineEmits<{ cancel: [] }>()

const prompt = computed(() => (props.kind === 'shift' ? SHIFT_PROMPT : movePrompt(mode.value)))
function setMode(value: unknown) {
  if (value === 'swap' || value === 'insert') mode.value = value
}
</script>

<template>
  <div
    class="bg-primary/10 mb-3 flex flex-wrap items-center justify-between gap-x-3 gap-y-2 rounded-md px-3 py-2 text-sm"
    role="status"
    data-testid="binder-move-banner"
  >
    <div class="flex min-w-0 flex-1 basis-64 flex-wrap items-center gap-x-3 gap-y-2">
      <ToggleGroup
        v-if="kind === 'move'"
        type="single"
        variant="outline"
        size="sm"
        class="bg-background shrink-0"
        :model-value="mode"
        aria-label="How the card lands"
        @update:model-value="setMode"
      >
        <ToggleGroupItem
          value="swap"
          class="data-[state=on]:bg-primary data-[state=on]:text-primary-foreground px-3 text-xs"
          >Swap</ToggleGroupItem
        >
        <ToggleGroupItem
          value="insert"
          class="data-[state=on]:bg-primary data-[state=on]:text-primary-foreground px-3 text-xs"
          >Insert</ToggleGroupItem
        >
      </ToggleGroup>
      <span class="min-w-0">{{ prompt }} Turn pages with the arrows.</span>
    </div>
    <Button variant="ghost" size="sm" @click="emit('cancel')"><X class="size-4" /> Cancel</Button>
  </div>
</template>
