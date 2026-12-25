<script setup lang="ts">
import { computed, ref, useId } from 'vue'
import { CalendarClock } from '@lucide/vue'
import type { DeckRotation } from '@/lib/api'
import { rotationHeadline, rotationSetNames, summarizeDeckRotation } from '@/lib/rotation'

// The deck's cards that are about to leave Standard, under the legality verdict. A notice about
// a coming date and not a verdict: a fully legal deck gets one, so it takes the warning tone and
// never the banner's words. The list rests at the banner's eight and opens to the rest.
const props = defineProps<{ rotation: DeckRotation }>()

const VISIBLE = 8
const headline = computed(() => rotationHeadline(summarizeDeckRotation(props.rotation)))
const sets = computed(() => rotationSetNames(props.rotation.sets))

const expanded = ref(false)
const listId = useId()
const hiddenCount = computed(() => Math.max(0, props.rotation.cards.length - VISIBLE))
const cards = computed(() =>
  expanded.value ? props.rotation.cards : props.rotation.cards.slice(0, VISIBLE),
)
</script>

<template>
  <div class="border-warning/40 bg-warning/10 flex items-start gap-2 rounded-lg border p-3 text-sm">
    <CalendarClock class="text-warning mt-0.5 size-4 shrink-0" aria-hidden="true" />
    <div class="min-w-0 flex-1">
      <p class="font-semibold">{{ headline }}</p>
      <p v-if="rotation.sets.length" class="text-muted-foreground mt-0.5">
        Sets leaving: {{ sets }}.
      </p>
      <ul
        v-if="cards.length"
        :id="listId"
        class="mt-2 grid gap-x-6 gap-y-1 sm:grid-cols-2 xl:grid-cols-4"
      >
        <li v-for="card in cards" :key="card.card_id" class="flex min-w-0 gap-1.5">
          <span class="text-muted-foreground shrink-0 tabular-nums">{{ card.quantity }}×</span>
          <span class="min-w-0 break-words">{{ card.name }}</span>
        </li>
      </ul>
      <button
        v-if="hiddenCount"
        type="button"
        class="text-muted-foreground hover:text-foreground focus-visible:ring-ring/50 mt-1.5 rounded-sm underline underline-offset-4 outline-none focus-visible:ring-3"
        :aria-expanded="expanded"
        :aria-controls="listId"
        @click="expanded = !expanded"
      >
        {{ expanded ? 'Show fewer' : `…and ${hiddenCount} more` }}
      </button>
    </div>
  </div>
</template>
