<script setup lang="ts" generic="W extends MoverWindow">
import { Button } from '@/components/ui/button'
import { CHANGE_WINDOW_OPTIONS } from '@/lib/valueChange'
import type { MoverWindow } from '@/lib/api'

// The segmented window picker the price-movement surfaces share — the collection landing's
// movers panel and the market trends page — so each offers the same windows with the same
// labels (1D / 7D / 30D / 1Y / 2Y / 3Y / All), in the same order, styled the same way. A plain
// `v-model` of the window token; the label names what the window scopes for AT. `options`
// narrows the vocabulary for a surface that can't answer every window (the market trends'
// `TREND_WINDOW_OPTIONS` drops All) — always a subset of `CHANGE_WINDOW_OPTIONS`, never new
// wording.
const model = defineModel<W>({ required: true })
withDefaults(
  defineProps<{
    label: string
    options?: readonly { value: W; label: string }[]
  }>(),
  {
    options: () => CHANGE_WINDOW_OPTIONS as unknown as readonly { value: W; label: string }[],
  },
)
</script>

<template>
  <div
    class="bg-muted/50 flex max-w-full flex-wrap items-center justify-end gap-1 rounded-lg p-0.5"
    role="group"
    :aria-label="label"
  >
    <Button
      v-for="opt in options"
      :key="opt.value"
      type="button"
      :variant="model === opt.value ? 'secondary' : 'ghost'"
      size="sm"
      class="h-8 px-2.5 text-xs font-medium"
      :aria-pressed="model === opt.value"
      @click="model = opt.value"
    >
      {{ opt.label }}
    </Button>
  </div>
</template>
