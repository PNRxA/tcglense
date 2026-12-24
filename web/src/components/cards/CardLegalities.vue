<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { ChevronDown, ChevronUp } from '@lucide/vue'
import type { Card } from '@/lib/api'
import { legalityLabel, MTG_FORMATS, statusOf, type LegalityStatus } from '@/lib/legality'

const props = defineProps<{
  card: Card
}>()

const STATUS_CHIP_CLASSES: Record<LegalityStatus, string> = {
  legal: 'bg-success/15 text-success',
  not_legal: 'bg-muted text-muted-foreground',
  banned: 'bg-destructive/15 text-destructive',
  restricted: 'bg-warning/15 text-warning',
}

// The panel opens on the widely-played formats only; "Show all formats" reveals the
// niche rest. Collapses again when the modal swaps to another card, like the rulings
// section, so a long-lived overlay doesn't leak one card's expansion to the next.
const showAll = ref(false)
watch(
  () => props.card.id,
  () => {
    showAll.value = false
  },
)

const hiddenCount = MTG_FORMATS.filter((format) => !format.popular).length

const formats = computed(() =>
  MTG_FORMATS.filter((format) => showAll.value || format.popular).map((format) => {
    const status = statusOf(props.card, format.key)
    return {
      ...format,
      status,
      statusLabel: status == null ? '—' : legalityLabel(status),
      statusClass: status == null ? 'bg-muted text-muted-foreground' : STATUS_CHIP_CLASSES[status],
    }
  }),
)
</script>

<template>
  <div v-if="card.legalities !== null" class="bg-card rounded-xl border p-4 shadow-sm">
    <h2 class="mb-3 text-sm font-semibold">Format legality</h2>
    <!-- As many columns as hold a chip and its label side by side. Counted from this panel's
      own width: the zone it sits in is narrow at widths where the viewport is not. -->
    <div class="grid grid-cols-[repeat(auto-fill,minmax(min(100%,10.5rem),1fr))] gap-x-4 gap-y-2">
      <div
        v-for="format in formats"
        :key="format.key"
        :data-format="format.key"
        class="flex min-w-0 items-center gap-2"
      >
        <span
          class="inline-flex w-20 shrink-0 items-center justify-center rounded px-2 py-0.5 text-xs font-medium"
          :class="format.statusClass"
        >
          {{ format.statusLabel }}
        </span>
        <span class="min-w-0 text-sm">{{ format.label }}</span>
      </div>
    </div>
    <button
      type="button"
      class="text-muted-foreground hover:text-foreground mt-3 inline-flex items-center gap-1 text-xs font-medium"
      :aria-expanded="showAll"
      @click="showAll = !showAll"
    >
      <component :is="showAll ? ChevronUp : ChevronDown" class="size-3.5" aria-hidden="true" />
      {{ showAll ? 'Show fewer formats' : `Show all formats (${hiddenCount} more)` }}
    </button>
  </div>
</template>
