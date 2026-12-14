<script setup lang="ts">
import { computed } from 'vue'
import { Bot, Crown, Eye, WifiOff } from '@lucide/vue'
import PlayBattlefield from '@/components/play/table/PlayBattlefield.vue'
import PlayCard from '@/components/play/table/PlayCard.vue'
import PlayCardMenu from '@/components/play/table/PlayCardMenu.vue'
import PlayRevealedHand from '@/components/play/table/PlayRevealedHand.vue'
import PlaySeatMarkers from '@/components/play/table/PlaySeatMarkers.vue'
import { usePlayTableContext } from '@/composables/usePlayTable'
import { revealedTopLabel, seatColor } from '@/lib/playTable'
import { cardHasMarks } from '@/lib/playCounters'
import type { PlayCardView, PlaySeatSnapshot, PlayZone } from '@/lib/api/play'

// One opponent, as seen from across the table.
//
// What is shown is decided by the server, not here: their hand and library arrive as **counts**
// (`hand_count` / `library_count`) — except a library top they have revealed (`library_top`),
// which every viewer gets as real cards on the library chip, and the hand cards revealed to the
// table or shown to this viewer alone, which get their own row (`PlayRevealedHand`, read off
// the hand's ids and `zone: 'hand'` only — a revealed library top is never drawn there) — and
// their face-down permanents arrive with `def: null`. So this board cannot leak what it doesn't
// have — the privacy rule lives in
// `view.rs`, and the UI simply renders whatever it was given.
//
// Their battlefield is the real thing scaled down (proportioned so the server's four rows all
// fit, and in the sheet with cards narrower than the server's slot pitch): same layout maths, same cards,
// same tapped rotation, hover preview intact. Read-only for gestures, but cards keep their
// context menu, because the one legal reach across the table — taking control of a permanent —
// belongs on the card it is about.
const props = withDefaults(
  defineProps<{
    seat: PlaySeatSnapshot
    /** Fill the container instead of taking a fixed slot in the desktop strip (the phone sheet). */
    full?: boolean
  }>(),
  { full: false },
)

const table = usePlayTableContext()

const commanders = computed<PlayCardView[]>(
  () => table.store.cardsIn(props.seat.id, 'command') as PlayCardView[],
)
const damageTaken = computed(() =>
  Object.entries(props.seat.commander_damage)
    .map(([from, value]) => ({ from: Number(from), value }))
    .filter((row) => row.value > 0),
)
/** How many of their cards in a pile carry counters (a suspended card deep in exile). */
function markedIn(zone: 'graveyard' | 'exile'): number {
  return (table.store.cardsIn(props.seat.id, zone) as PlayCardView[]).filter(cardHasMarks).length
}
/** Their library's revealed top, top first — public, so shown face up. */
const libraryTop = computed<PlayCardView[]>(
  () => table.store.cardsIn(props.seat.id, 'library') as PlayCardView[],
)
const isActive = computed(() => table.store.turn?.active_seat === props.seat.id)

function openZone(zone: PlayZone) {
  table.openViewer({ kind: 'zone', seatId: props.seat.id, zone })
}

function sourceName(seatId: number): string {
  return table.store.seatById(seatId)?.name ?? 'a player who left'
}
</script>

<template>
  <article
    class="bg-muted/30 flex flex-col gap-1.5 rounded-lg border p-2"
    :class="[
      full ? 'w-full' : 'w-[22rem] shrink-0 sm:w-[26rem]',
      isActive ? 'border-primary/60' : '',
      seat.out ? 'opacity-60' : '',
    ]"
    :aria-label="`${seat.name}, ${seat.life} life`"
  >
    <div class="flex items-center gap-1.5">
      <span
        class="size-2 shrink-0 rounded-full"
        :style="{ backgroundColor: seatColor(seat.seat_index) }"
        aria-hidden="true"
      />
      <p class="min-w-0 flex-1 truncate text-sm font-medium">
        {{ seat.name }}
        <span v-if="seat.deck_name" class="text-muted-foreground text-xs">
          · {{ seat.deck_name }}</span
        >
      </p>
      <!-- An assistant seat plays over MCP and holds no socket: no connection state to show
           (the lobby's guard, too). -->
      <WifiOff
        v-if="!seat.connected && !seat.is_assistant"
        class="text-muted-foreground size-3.5 shrink-0"
        aria-label="Disconnected"
      />
      <Bot v-if="seat.is_assistant" class="text-info size-3.5 shrink-0" aria-label="AI assistant" />
      <Crown
        v-if="seat.is_host"
        class="text-muted-foreground size-3.5 shrink-0"
        aria-label="Host"
      />
      <span
        class="text-xl leading-none font-semibold tabular-nums"
        :class="seat.life <= 0 ? 'text-destructive' : seat.life <= 5 ? 'text-warning' : ''"
        >{{ seat.life }}</span
      >
    </div>

    <!-- Every player counter, designation and flag the seat holds — poison still the loud one. -->
    <PlaySeatMarkers :seat="seat" :table="table.store.table" />

    <div class="flex flex-wrap items-center gap-1 text-[0.7rem]">
      <span
        v-for="row in damageTaken"
        :key="row.from"
        class="bg-warning/15 text-warning rounded px-1.5 py-0.5"
      >
        {{ row.value }} from {{ sourceName(row.from) }}
      </span>
      <span class="bg-muted text-muted-foreground rounded px-1.5 py-0.5">
        Hand {{ seat.hand_count }}
      </span>
      <!-- A revealed top turns the library count into a way in: the top card face up, and a
           click lists everything showing. -->
      <button
        v-if="libraryTop.length > 0"
        type="button"
        class="bg-info/15 text-info hover:bg-info/25 flex items-center gap-1 rounded px-1.5 py-0.5"
        :aria-label="`Library ${seat.library_count}, ${revealedTopLabel(libraryTop)}`"
        data-play-revealed
        @click="table.openRevealedTop(seat.id)"
      >
        <span class="w-4 shrink-0">
          <PlayCard
            :card="libraryTop[0]!"
            :game="table.store.game"
            size="small"
            :interactive="false"
            :marks="false"
          />
        </span>
        Library {{ seat.library_count }} <Eye class="size-3" aria-hidden="true" />{{
          libraryTop.length
        }}
      </button>
      <span v-else class="bg-muted text-muted-foreground rounded px-1.5 py-0.5">
        Library {{ seat.library_count }}
      </span>
      <!-- A count only: their sideboard's cards are never sent, so there is nothing to open. -->
      <span
        v-if="seat.sideboard_count > 0"
        class="bg-muted text-muted-foreground rounded px-1.5 py-0.5"
        data-play-sideboard-count
      >
        Sideboard {{ seat.sideboard_count }}
      </span>
      <button
        type="button"
        class="bg-muted text-muted-foreground hover:text-foreground rounded px-1.5 py-0.5"
        @click="openZone('graveyard')"
      >
        Graveyard {{ seat.graveyard.length
        }}<span v-if="markedIn('graveyard') > 0" class="text-info">
          · {{ markedIn('graveyard') }} with counters</span
        >
      </button>
      <button
        type="button"
        class="bg-muted text-muted-foreground hover:text-foreground rounded px-1.5 py-0.5"
        @click="openZone('exile')"
      >
        Exile {{ seat.exile.length
        }}<span v-if="markedIn('exile') > 0" class="text-info">
          · {{ markedIn('exile') }} with counters</span
        >
      </button>
    </div>

    <PlayRevealedHand :seat="seat" />

    <div class="flex gap-1.5">
      <div v-if="commanders.length > 0" class="flex w-12 shrink-0 flex-col gap-1">
        <PlayCardMenu v-for="card in commanders" :key="card.id" :card="card" zone="command">
          <PlayCard :card="card" :game="table.store.game" size="small" />
        </PlayCardMenu>
      </div>
      <!-- Proportioned, not a fixed height: the server lays a board out in four rows by type
           (`engine::layout`), and a card's height follows its width (a % of the board), so
           only a fixed aspect keeps all four rows — and every title bar — on the board. -->
      <div class="min-w-0 flex-1" :class="full ? 'aspect-square' : 'aspect-[11/5]'">
        <PlayBattlefield
          :seat-id="seat.id"
          :interactive="false"
          menu
          :card-width="full ? '12%' : '9.5%'"
        />
      </div>
    </div>
  </article>
</template>
