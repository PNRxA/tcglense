<script setup lang="ts">
import { computed } from 'vue'
import PlayCard from '@/components/play/table/PlayCard.vue'
import PlayCardMenu from '@/components/play/table/PlayCardMenu.vue'
import { usePlayTableContext } from '@/composables/usePlayTable'
import { handVisibility, visibleHandCards } from '@/lib/playTableHand'
import type { PlayCardView, PlaySeatSnapshot } from '@/lib/api/play'

// The cards of someone else's hand that this viewer may see.
//
// The server decides which those are: `seat.hand` for a seat that isn't mine lists only the ids
// revealed to the whole table plus any shown to me alone, and a card that stops being visible
// leaves through the patch's `removed`. So this renders exactly what arrived — two runs, each
// labelled with *why* it is visible, because "everyone can see this" and "only you can see
// this" call for different table manners — and nothing at all when the list is empty.
//
// Read-only: a card in their hand is theirs to act on. The card keeps its context menu only for
// "View larger", which is the phone's way to read a card (a finger has no hover preview).
const props = defineProps<{ seat: PlaySeatSnapshot }>()

const table = usePlayTableContext()

const cards = computed(() =>
  visibleHandCards(props.seat, (id) => table.store.card(id) as PlayCardView | undefined),
)

const groups = computed(() => {
  const viewer = table.store.mySeatId
  const revealed: PlayCardView[] = []
  const shown: PlayCardView[] = []
  for (const card of cards.value) {
    const why = handVisibility(card, viewer)
    if (why === 'revealed') revealed.push(card)
    else if (why === 'shown') shown.push(card)
  }
  return [
    {
      key: 'revealed',
      label: 'Revealed from hand',
      chip: 'bg-info/15 text-info',
      cards: revealed,
    },
    {
      key: 'shown',
      label: 'Shown only to you',
      chip: 'bg-warning/15 text-warning',
      cards: shown,
    },
  ].filter((group) => group.cards.length > 0)
})

function hover(event: PointerEvent | FocusEvent, card: PlayCardView | null) {
  const target = event.currentTarget
  const pointerType = 'pointerType' in event ? event.pointerType : undefined
  table.hoverCard(card, target instanceof HTMLElement ? target : null, pointerType)
}
</script>

<template>
  <div
    v-if="groups.length > 0"
    class="flex flex-wrap gap-x-3 gap-y-1"
    data-play-revealed-hand
    :aria-label="`${seat.name}'s visible hand cards`"
    role="group"
  >
    <section
      v-for="group in groups"
      :key="group.key"
      class="flex min-w-0 flex-col gap-1"
      :data-play-hand-visibility="group.key"
    >
      <h4 class="text-[0.65rem] leading-tight">
        <span class="rounded px-1.5 py-0.5 font-medium" :class="group.chip">
          {{ group.label }}
        </span>
      </h4>
      <div class="flex flex-wrap gap-1">
        <div v-for="card in group.cards" :key="card.id" class="w-12 shrink-0">
          <PlayCardMenu :card="card" zone="hand">
            <PlayCard
              :card="card"
              :game="table.store.game"
              size="small"
              @pointerenter="(event: PointerEvent) => hover(event, card)"
              @pointerleave="(event: PointerEvent) => hover(event, null)"
              @focus="(event: FocusEvent) => hover(event, card)"
              @blur="(event: FocusEvent) => hover(event, null)"
            />
          </PlayCardMenu>
        </div>
      </div>
    </section>
  </div>
</template>
