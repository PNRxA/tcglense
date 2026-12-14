<script setup lang="ts">
import { computed } from 'vue'
import { Eye } from '@lucide/vue'
import { Button } from '@/components/ui/button'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { usePlayTableContext } from '@/composables/usePlayTable'
import { PLAY_SHOW_HAND_HINT, handMenuItems, type PlayHandMenuItem } from '@/lib/playTableHand'
import type { PlayCardView } from '@/lib/api/play'

// What to do with my whole hand at once: reveal it to the table (or hide it again), show it to
// one player only, or stop showing it to someone.
//
// Hand-level, so it sits on the hand itself — the one row that is on screen on every layout,
// phone included — rather than in the library menu with mulligan (which is about the library)
// or the table menu (which is about ending the game). Each entry is one action; the list is
// `handMenuItems`, so what is offered is asserted there rather than read off `v-if`s.
//
// The small print is load-bearing: showing a hand covers the cards in it *now*. A card drawn
// afterwards is not shown to anyone, and the label says so before the player relies on it.
const table = usePlayTableContext()

const hand = computed<PlayCardView[]>(() => {
  const seatId = table.store.mySeatId
  return seatId === null ? [] : (table.store.cardsIn(seatId, 'hand') as PlayCardView[])
})

const items = computed(() => handMenuItems(hand.value, table.shareTargets.value, table.store.seats))
/** The reveal/hide entry leads; the per-seat entries are their own run. */
const toggle = computed(() =>
  items.value.filter((item) => item.kind === 'reveal_hand' || item.kind === 'hide_hand'),
)
const perSeat = computed(() =>
  items.value.filter((item) => item.kind === 'show_hand' || item.kind === 'unshow_hand'),
)

function select(item: PlayHandMenuItem) {
  table.runHandMenuItem(item)
}

defineExpose({ items, select })
</script>

<template>
  <DropdownMenu>
    <DropdownMenuTrigger as-child>
      <Button
        variant="ghost"
        size="icon-sm"
        aria-label="Reveal or show your hand"
        title="Reveal or show your hand"
        :disabled="!table.canAct.value || items.length === 0"
        data-play-hand-menu
      >
        <Eye class="size-4" />
      </Button>
    </DropdownMenuTrigger>
    <DropdownMenuContent align="start" side="top" class="w-60">
      <DropdownMenuLabel class="text-muted-foreground text-xs font-normal">
        {{ PLAY_SHOW_HAND_HINT }}
      </DropdownMenuLabel>
      <DropdownMenuItem
        v-for="item in toggle"
        :key="item.kind"
        :data-play-hand-item="item.kind"
        @select="select(item)"
      >
        {{ item.label }}
      </DropdownMenuItem>
      <DropdownMenuSeparator v-if="toggle.length > 0 && perSeat.length > 0" />
      <DropdownMenuItem
        v-for="item in perSeat"
        :key="`${item.kind}-${'seat' in item ? item.seat : ''}`"
        :data-play-hand-item="item.kind"
        @select="select(item)"
      >
        {{ item.label }}
      </DropdownMenuItem>
    </DropdownMenuContent>
  </DropdownMenu>
</template>
