<script setup lang="ts">
import { computed } from 'vue'
import CardImage from '@/components/cards/CardImage.vue'
import type { Card, ScanMatch } from '@/lib/api'
import { hasFaceImages } from '@/lib/cardFaces'
import { printingMetadataLabel } from '@/lib/printings'

// The last capture's ranked visual matches, nearest first — art to tap when the pick is wrong. A
// match on a card's other face shows that face, so the tile looks like the card being held.
const props = defineProps<{
  game: string
  candidates: ScanMatch[]
  selectedId: string
  disabled: boolean
}>()

const emit = defineEmits<{ pick: [Card] }>()

/** Tiles worth showing: the scan ranks more printings than anyone would swipe through. The
 * selected one always shows, wherever it ranked. */
const SHOWN = 8
const shown = computed(() =>
  props.candidates.filter(({ card }, index) => index < SHOWN || card.id === props.selectedId),
)

function faceOf({ card, face_index }: ScanMatch): number | undefined {
  return face_index > 0 && hasFaceImages(card) ? face_index : undefined
}
</script>

<template>
  <div class="rounded-xl border p-3">
    <p class="text-muted-foreground mb-2 text-xs font-medium">
      Closest visual matches — choose the right artwork
    </p>
    <div class="flex gap-2 overflow-x-auto pb-1">
      <button
        v-for="candidate in shown"
        :key="candidate.card.id"
        type="button"
        class="group w-24 shrink-0 rounded-md text-left focus-visible:ring-2 focus-visible:outline-none"
        :aria-label="`Pick ${candidate.card.name}, ${printingMetadataLabel(candidate.card)}`"
        :aria-pressed="candidate.card.id === selectedId"
        :disabled="disabled"
        @click="emit('pick', candidate.card)"
      >
        <CardImage
          :game="game"
          :id="candidate.card.id"
          :name="candidate.card.name"
          :has-image="candidate.card.has_image"
          :face="faceOf(candidate)"
          size="small"
          class="w-full rounded-md ring-2 transition"
          :class="
            candidate.card.id === selectedId
              ? 'ring-primary'
              : 'ring-transparent group-hover:ring-muted-foreground/40'
          "
        />
        <span class="mt-1 block truncate text-xs font-medium">{{ candidate.card.name }}</span>
        <span class="text-muted-foreground block truncate text-[0.6875rem]">
          {{ printingMetadataLabel(candidate.card) }}
        </span>
      </button>
    </div>
  </div>
</template>
