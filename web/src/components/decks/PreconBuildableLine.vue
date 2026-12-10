<script setup lang="ts">
import { computed } from 'vue'
import { CircleCheck } from '@lucide/vue'
import { useCurrency } from '@/composables/useCurrency'
import type { BuildablePrecon } from '@/lib/api'
import { buildableCostLine, buildableProgressLine, isComplete } from '@/lib/buildablePrecons'

// How much of a precon the reader's collection already holds (issue #762), under its browse
// tile while the browse is ranked by the collection: a thin meter for the percentage, the
// "83% · 12 cards to go" line, and what finishing it costs at the cheapest printings. The
// wording is `lib/buildablePrecons`' (shared with the precon page's "to finish" panel); this
// only lays it out. A complete deck says so instead, in the success tone.
const props = defineProps<{ row: BuildablePrecon }>()

const money = useCurrency()
const complete = computed(() => isComplete(props.row))
const progress = computed(() => buildableProgressLine(props.row))
const cost = computed(() => buildableCostLine(props.row, money.formatUsd))
// The meter is the ranking's own share, floored like the label so the two agree.
const width = computed(() => `${Math.floor(Math.min(1, Math.max(0, props.row.share)) * 100)}%`)
</script>

<template>
  <div class="mt-1.5 space-y-1" data-testid="precon-buildable">
    <p
      v-if="complete"
      class="text-success inline-flex items-center gap-1 text-sm font-medium"
      title="Your collection holds every card in the deck"
    >
      <CircleCheck class="size-3.5 shrink-0" aria-hidden="true" />
      Complete · you own every card
    </p>
    <template v-else>
      <div class="bg-muted h-1.5 w-full max-w-40 overflow-hidden rounded-full" role="presentation">
        <div class="bg-primary h-full rounded-full" :style="{ width }" />
      </div>
      <p class="text-sm tabular-nums">{{ progress }}</p>
      <p v-if="cost" class="text-muted-foreground text-xs tabular-nums" :title="cost.title">
        {{ cost.text }}
      </p>
    </template>
  </div>
</template>
