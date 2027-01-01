<script setup lang="ts">
import { computed } from 'vue'
import { Bot, Eye, EyeOff, Hand, Layers, WifiOff } from '@lucide/vue'
import { Sheet, SheetContent, SheetTitle } from '@/components/ui/sheet'
import PlayCard from '@/components/play/table/PlayCard.vue'
import PlayOpponentBoard from '@/components/play/table/PlayOpponentBoard.vue'
import PlaySeatMarkers from '@/components/play/table/PlaySeatMarkers.vue'
import { usePlayTableContext } from '@/composables/usePlayTable'
import { seatColor } from '@/lib/playTable'
import { visibleHandCards } from '@/lib/playTableHand'
import { seatMarkers } from '@/lib/playCounters'
import type { PlayCardView, PlaySeatSnapshot } from '@/lib/api/play'

// The other players, on a phone.
//
// A full opponent board is ~200px tall; three of them is the whole screen. But you do not read
// an opponent's board continuously — you read their **life**, and you look at their board when
// something happens on it. So the phone gets a chip per seat: a commander thumb, the name, the
// life, and the counts that decide whether you can act (hand, library, and how many face-down
// permanents they have, because "two morphs" is a threat and a `def: null` card is exactly how
// the server tells us one exists without telling us what it is).
//
// A hand card they revealed (or showed to me alone) adds an eye chip with the count; the cards
// themselves are on their board in the sheet.
//
// Tapping a chip opens that opponent's real board in a sheet — the same `PlayOpponentBoard` the
// desktop shows, so their battlefield, graveyard and exile all work from there. The strip
// itself never grows past one chip's height; it scrolls sideways.
const table = usePlayTableContext()
const store = table.store

/** The chip's thumb: their commander, else whatever sits in the zone (a companion). */
function commander(seat: PlaySeatSnapshot): PlayCardView | null {
  const zone = store.cardsIn(seat.id, 'command') as PlayCardView[]
  return zone.find((card) => card.def?.is_commander) ?? zone[0] ?? null
}

/** How many cards of their library's top they are showing the table (`library_top`). */
function revealedCount(seat: PlaySeatSnapshot): number {
  return store.cardsIn(seat.id, 'library').length
}

/** The chip's accessible name: who, their life, a sideboard and a revealed library top if any. */
function chipLabel(seat: PlaySeatSnapshot): string {
  const sideboard = seat.sideboard_count > 0 ? `, sideboard ${seat.sideboard_count}` : ''
  const revealed = revealedCount(seat)
  const top = revealed > 0 ? `, ${revealed} revealed on top of their library` : ''
  return `${seat.name}, ${seat.life} life${sideboard}${top} — open their board`
}

/** How many of their permanents this viewer is allowed to know exist but not identify. */
function faceDownCount(seat: PlaySeatSnapshot): number {
  return (store.cardsIn(seat.id, 'battlefield') as PlayCardView[]).filter(
    (card) => card.def === null || card.face_down,
  ).length
}

/**
 * How many of their hand cards this viewer can see (revealed, or shown to me alone). The cards
 * themselves are on their board in the sheet; the chip only says there is something to look at.
 */
function visibleHandCount(seat: PlaySeatSnapshot): number {
  return visibleHandCards(seat, (id) => store.card(id) as PlayCardView | undefined).length
}

/**
 * A button's contents aren't read out past its label, so the chip *describes* itself with its
 * markers (every one, including those folded into "+N").
 */
function markersDescription(seat: PlaySeatSnapshot): string | undefined {
  const markers = seatMarkers(seat, store.table).map((marker) => marker.label)
  return markers.length > 0 ? markers.join(', ') : undefined
}

const openSeat = computed(() =>
  table.openOpponent.value === null ? null : (store.seatById(table.openOpponent.value) ?? null),
)
</script>

<template>
  <div
    v-if="store.opponents.length > 0"
    class="flex shrink-0 gap-1.5 overflow-x-auto"
    aria-label="Opponents"
  >
    <button
      v-for="seat in store.opponents"
      :key="seat.id"
      type="button"
      class="bg-card hover:border-ring/60 flex w-40 shrink-0 items-center gap-1.5 rounded-lg border p-1 text-left transition-colors"
      :class="[
        store.turn?.active_seat === seat.id ? 'border-primary/60' : '',
        seat.out ? 'opacity-60' : '',
      ]"
      :aria-label="chipLabel(seat)"
      :aria-description="markersDescription(seat)"
      @click="table.openOpponent.value = seat.id"
    >
      <span class="w-7 shrink-0">
        <PlayCard
          v-if="commander(seat)"
          :card="commander(seat)!"
          :game="store.game"
          size="small"
          :interactive="false"
          :marks="false"
        />
        <span
          v-else
          class="bg-muted/40 block aspect-[61/85] w-full rounded-sm border border-dashed"
          aria-hidden="true"
        />
      </span>
      <span class="min-w-0 flex-1">
        <span class="flex items-center gap-1">
          <span
            class="size-1.5 shrink-0 rounded-full"
            :style="{ backgroundColor: seatColor(seat.seat_index) }"
            aria-hidden="true"
          />
          <span class="min-w-0 flex-1 truncate text-[0.7rem] leading-tight">{{ seat.name }}</span>
          <Bot
            v-if="seat.is_assistant"
            class="text-info size-3 shrink-0"
            aria-label="AI assistant"
          />
          <!-- An assistant seat holds no socket: no connection state to show. -->
          <WifiOff
            v-if="!seat.connected && !seat.is_assistant"
            class="text-muted-foreground size-3 shrink-0"
            aria-hidden="true"
          />
        </span>
        <span class="flex items-baseline gap-1">
          <span
            class="text-base leading-tight font-semibold tabular-nums"
            :class="seat.life <= 0 ? 'text-destructive' : seat.life <= 5 ? 'text-warning' : ''"
            >{{ seat.life }}</span
          >
          <span
            class="text-muted-foreground flex items-center gap-0.5 truncate text-[0.6rem] tabular-nums"
          >
            <Hand class="size-2.5" aria-hidden="true" />{{ seat.hand_count }}
            <Layers class="ml-0.5 size-2.5" aria-hidden="true" />{{ seat.library_count }}
            <!-- Their sideboard: a count and nothing more — not one card of it is ever sent. -->
            <template v-if="seat.sideboard_count > 0">
              <span class="ml-0.5" aria-hidden="true">SB</span>{{ seat.sideboard_count }}
            </template>
          </span>
          <!-- Their library top is showing: the board in the sheet has it face up. -->
          <span
            v-if="revealedCount(seat) > 0"
            class="bg-info/15 text-info flex shrink-0 items-center gap-0.5 rounded px-1 text-[0.6rem] tabular-nums"
            aria-hidden="true"
          >
            <Eye class="size-2.5" aria-hidden="true" />{{ revealedCount(seat) }}
          </span>
        </span>
        <!-- Their counters and designations, on one line: three chips at most, then "+N". -->
        <PlaySeatMarkers :seat="seat" :table="store.table" :limit="3" dense class="mt-0.5" />
      </span>
      <span
        v-if="visibleHandCount(seat) > 0"
        class="bg-info/15 text-info flex shrink-0 items-center gap-0.5 rounded px-1 text-[0.6rem] tabular-nums"
        :aria-label="`${visibleHandCount(seat)} of their hand cards visible to you`"
        data-play-visible-hand
      >
        <Hand class="size-3" aria-hidden="true" />{{ visibleHandCount(seat) }}
      </span>
      <span
        v-if="faceDownCount(seat) > 0"
        class="text-muted-foreground bg-muted flex shrink-0 items-center gap-0.5 rounded px-1 text-[0.6rem] tabular-nums"
        :aria-label="`${faceDownCount(seat)} face down`"
      >
        <EyeOff class="size-3" aria-hidden="true" />{{ faceDownCount(seat) }}
      </span>
    </button>
  </div>

  <!-- The real board, when you actually want to look at it. -->
  <Sheet
    :open="openSeat !== null"
    @update:open="(value: boolean) => !value && (table.openOpponent.value = null)"
  >
    <SheetContent side="bottom" class="max-h-[85dvh] px-safe-3 pb-safe-3 overflow-y-auto pt-3">
      <SheetTitle class="text-sm">{{ openSeat?.name ?? 'Opponent' }}</SheetTitle>
      <PlayOpponentBoard v-if="openSeat" :seat="openSeat" full class="mt-2" />
    </SheetContent>
  </Sheet>
</template>
