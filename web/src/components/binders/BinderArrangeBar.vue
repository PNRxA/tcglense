<script setup lang="ts">
import { computed } from 'vue'
import { ArrowRightLeft, Check, ListChecks, ListX, Shrink, Trash2, X } from '@lucide/vue'
import { Button } from '@/components/ui/button'
import { describeSummary, type SelectionSummary } from '@/lib/binderArrange'

// Rearrange mode's toolbar, kept on screen while the binder scrolls (sticky under the site
// header; it wraps on a phone): what is selected, and the actions over it — select the page on
// show, move the block (then pick where its first pocket lands), remove it (pockets kept, or
// closed up), clear the selection, close every empty pocket in the binder, and leave the mode.
// While the block's landing spot is picked it says so, with a cancel, instead.
const props = defineProps<{
  summary: SelectionSummary
  /** The block's landing spot is being picked. */
  picking: boolean
  busy: boolean
  /** Empty pockets "Close empty pockets" would close (0 disables it). */
  emptyCount: number
}>()
const emit = defineEmits<{
  selectPage: []
  move: []
  remove: []
  removeCloseUp: []
  clear: []
  compact: []
  cancelPick: []
  done: []
}>()

const count = computed(() => props.summary.cards + props.summary.gaps + props.summary.empty)
const none = computed(() => count.value === 0 || props.busy)
</script>

<template>
  <div
    class="bg-background/95 top-safe-2 sticky z-30 mb-3 rounded-md border px-3 py-2 shadow-sm backdrop-blur"
    role="toolbar"
    aria-label="Rearrange pockets"
    data-testid="binder-arrange-bar"
  >
    <div v-if="picking" class="flex flex-wrap items-center justify-between gap-2 text-sm">
      <span role="status">
        Pick the pocket where the first of the {{ count }} selected lands — the block goes in there,
        and the pockets in between move to make room.
      </span>
      <Button variant="ghost" size="sm" @click="emit('cancelPick')">
        <X class="size-4" /> Cancel
      </Button>
    </div>
    <template v-else>
      <p class="mb-2 text-sm" role="status" aria-live="polite">
        <span class="font-medium tabular-nums">{{ count }} selected</span>
        <span v-if="count" class="text-muted-foreground"> · {{ describeSummary(summary) }}</span>
        <span v-else class="text-muted-foreground">
          · Click pockets to select them; Shift-click selects a run.</span
        >
      </p>
      <div class="flex flex-wrap gap-2">
        <Button variant="outline" size="sm" :disabled="busy" @click="emit('selectPage')">
          <ListChecks class="size-4" /> Select page
        </Button>
        <Button variant="outline" size="sm" :disabled="none" @click="emit('move')">
          <ArrowRightLeft class="size-4" /> Move…
        </Button>
        <Button variant="outline" size="sm" :disabled="none" @click="emit('remove')">
          <Trash2 class="size-4" /> Remove
        </Button>
        <Button variant="outline" size="sm" :disabled="none" @click="emit('removeCloseUp')">
          <ListX class="size-4" /> Remove &amp; close up
        </Button>
        <Button variant="ghost" size="sm" :disabled="none" @click="emit('clear')">
          <X class="size-4" /> Clear selection
        </Button>
        <Button
          variant="outline"
          size="sm"
          :disabled="busy || emptyCount === 0"
          :title="emptyCount === 0 ? 'No empty pocket before the last card or gap.' : undefined"
          @click="emit('compact')"
        >
          <Shrink class="size-4" /> Close empty pockets
        </Button>
        <Button size="sm" class="ml-auto" @click="emit('done')">
          <Check class="size-4" /> Done
        </Button>
      </div>
    </template>
  </div>
</template>
