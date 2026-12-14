<script setup lang="ts">
import { computed } from 'vue'
import { Minus, Plus } from '@lucide/vue'
import { Button } from '@/components/ui/button'
import { usePlayTableContext } from '@/composables/usePlayTable'
import { counterChips } from '@/lib/playTable'
import { commanderTax } from '@/lib/playCounters'
import type { PlayCardView } from '@/lib/api/play'

// The steppers under one of my own cards in the zone viewer: each counter it carries, and —
// for my face-up commander — its recorded casts from the command zone (the tax is twice it).
//
// The card menu offers the same steps, but a finger in a dialog has no right-click and a long
// press is a hidden gesture; a suspended card's time counters are ticked down every upkeep, so
// they get buttons. A "−" is never offered below zero (the engine refuses a no-op), and adding
// a brand-new counter stays in the card menu ("Add a counter…"), where its name is asked for.
const props = defineProps<{ card: PlayCardView }>()

const table = usePlayTableContext()

const chips = computed(() => counterChips(props.card).filter((chip) => chip.value > 0))
const commander = computed(
  () =>
    Boolean(props.card.def?.is_commander) &&
    !props.card.face_down &&
    props.card.owner === props.card.controller,
)
const casts = computed(() => props.card.commander_casts ?? 0)
</script>

<template>
  <div
    v-if="chips.length > 0 || commander"
    class="space-y-0.5 text-[0.65rem]"
    data-play-card-counters
  >
    <div v-for="chip in chips" :key="chip.name" class="flex items-center gap-0.5">
      <Button
        variant="ghost"
        size="icon-sm"
        class="size-6"
        :disabled="!table.canTrack.value"
        :aria-label="`Remove a ${chip.name} counter`"
        @click="table.cardCounter(card, chip.name, -1)"
      >
        <Minus class="size-3" />
      </Button>
      <span class="min-w-0 flex-1 truncate text-center tabular-nums" :title="chip.name">
        {{ chip.name }} {{ chip.value }}
      </span>
      <Button
        variant="ghost"
        size="icon-sm"
        class="size-6"
        :disabled="!table.canTrack.value"
        :aria-label="`Add a ${chip.name} counter`"
        @click="table.cardCounter(card, chip.name, 1)"
      >
        <Plus class="size-3" />
      </Button>
    </div>
    <div v-if="commander" class="flex items-center gap-0.5">
      <Button
        variant="ghost"
        size="icon-sm"
        class="size-6"
        :disabled="!table.canTrack.value || casts <= 0"
        aria-label="Undo a cast from the command zone"
        @click="table.commanderCast(card, -1)"
      >
        <Minus class="size-3" />
      </Button>
      <span class="min-w-0 flex-1 truncate text-center tabular-nums">
        Tax {{ commanderTax(card) }}
      </span>
      <Button
        variant="ghost"
        size="icon-sm"
        class="size-6"
        :disabled="!table.canTrack.value"
        aria-label="Record a cast from the command zone"
        @click="table.commanderCast(card, 1)"
      >
        <Plus class="size-3" />
      </Button>
    </div>
  </div>
</template>
