<script setup lang="ts">
import { ChevronLeft, ChevronRight } from '@lucide/vue'
import { Button } from '@/components/ui/button'
import { monthLabel } from '@/lib/releases'

// The release calendar's Older / Newer pair: one whole window per step, each button disabled
// at its bound. Rendered above the month sections (inside the navigator) and again below them,
// so a reader who reaches the oldest month on the page can keep going back without scrolling up.
defineProps<{
  /** The newest month of the next-older window, or `null` at the first set's month. */
  older: string | null
  /** The newest month of the next-newer window, or `null` at the latest bound. */
  newer: string | null
}>()

const emit = defineEmits<{ go: [month: string] }>()
</script>

<template>
  <div class="flex items-center gap-2">
    <Button
      variant="outline"
      size="sm"
      :disabled="!older"
      :aria-label="older ? `Older releases, up to ${monthLabel(older)}` : 'Older releases'"
      data-test="release-older"
      @click="older && emit('go', older)"
    >
      <ChevronLeft />
      Older
    </Button>
    <Button
      variant="outline"
      size="sm"
      :disabled="!newer"
      :aria-label="newer ? `Newer releases, up to ${monthLabel(newer)}` : 'Newer releases'"
      data-test="release-newer"
      @click="newer && emit('go', newer)"
    >
      Newer
      <ChevronRight />
    </Button>
  </div>
</template>
