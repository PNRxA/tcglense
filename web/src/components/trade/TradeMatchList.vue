<script setup lang="ts">
import { computed } from 'vue'
import { EyeOff } from '@lucide/vue'
import TradeLineRow from '@/components/trade/TradeLineRow.vue'
import { useCurrency } from '@/composables/useCurrency'
import type { TradeMode, TradeSide } from '@/lib/api'
import {
  tradeLineContext,
  tradeSideLine,
  tradeTruncatedNote,
  type TradeDirection,
} from '@/lib/trade'

// One full match list of the trade page — "They have what you want" (`receive`) or "You have
// what they want" (`give`): every line, its copies and price, and the side's totals with the
// unpriced copies counted. A `give` side the server couldn't read (the friend's wish list is
// private) says so instead of posing as an empty list.
const props = defineProps<{
  game: string
  side: TradeSide
  direction: TradeDirection
  title: string
  friend: string
  mode: TradeMode
}>()
const money = useCurrency()

const totalsLine = computed(() => tradeSideLine(props.side.totals, money.formatUsd))
const truncatedNote = computed(() => tradeTruncatedNote(props.side.totals, props.side.data.length))
const emptyText = computed(() =>
  props.direction === 'receive'
    ? `${props.friend} holds nothing on your wish list.`
    : `You hold nothing on ${props.friend}’s wish list.`,
)
</script>

<template>
  <section class="min-w-0" :data-testid="`trade-list-${direction}`">
    <div class="mb-2 flex flex-wrap items-baseline justify-between gap-x-3 gap-y-1">
      <h2 class="text-base font-semibold">{{ title }}</h2>
      <p
        v-if="side.available && side.totals.lines > 0"
        class="text-muted-foreground text-sm tabular-nums"
      >
        {{ totalsLine }}
      </p>
    </div>

    <div
      v-if="!side.available"
      class="text-muted-foreground flex gap-2 rounded-lg border border-dashed p-4 text-sm"
      data-testid="trade-wishlist-private"
    >
      <EyeOff class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
      <span>
        {{ friend }}’s wish list isn’t public, so we can’t see what they want. Ask them to share it
        from their wish list’s settings.
      </span>
    </div>
    <p
      v-else-if="side.data.length === 0"
      class="text-muted-foreground rounded-lg border border-dashed p-4 text-sm"
    >
      {{ emptyText }}
    </p>
    <template v-else>
      <ul>
        <li v-for="line in side.data" :key="`${line.card.id}:${line.finish}`">
          <TradeLineRow
            :game="game"
            :line="line"
            :context="tradeLineContext(line, direction, friend, mode)"
          />
        </li>
      </ul>
      <p v-if="truncatedNote" class="text-warning mt-2 text-xs">{{ truncatedNote }}</p>
    </template>
  </section>
</template>
