<script setup lang="ts">
import { TrendingDown, TrendingUp } from '@lucide/vue'
import MoverRow from '@/components/shared/MoverRow.vue'
import type {
  CollectionMover,
  CollectionSealedMover,
  TrendCardMover,
  TrendProductMover,
} from '@/lib/api'

type Mover = CollectionMover | CollectionSealedMover | TrendCardMover | TrendProductMover

// The gainers / losers pair every price-movement surface lays out the same way — the
// collection's "Biggest movers" panel and the market trends page: two columns from `sm` up
// (one on a phone), each a tinted heading over its MoverRows, with a per-side "No gainers." /
// "No losers." line. Presentational only: the caller owns the query, the window and every
// empty-or-loading state of the whole pair.
withDefaults(
  defineProps<{
    game: string
    gainers: readonly Mover[]
    losers: readonly Mover[]
    /** Passed through to each MoverRow: show the baseline price beside the current one. */
    showPrev?: boolean
    gainersLabel?: string
    losersLabel?: string
  }>(),
  { showPrev: false, gainersLabel: 'Gainers', losersLabel: 'Losers' },
)

function moverKey(mover: Mover) {
  return 'product' in mover ? `product:${mover.product.id}` : `card:${mover.card.id}`
}
</script>

<template>
  <div class="grid gap-x-6 gap-y-4 xl:grid-cols-2">
    <!-- `min-w-0`: these sections are grid items, which default to `min-width: auto` and so
         refuse to shrink below their rows' min-content. On a narrow (mobile) single column
         that let each MoverRow overflow the card, clipping the price column off the right
         edge; allowing the track to shrink lets the row's name truncate instead. -->
    <section class="min-w-0">
      <h3
        class="text-success flex items-center gap-1.5 text-xs font-semibold tracking-wide uppercase"
      >
        <TrendingUp class="size-3.5" aria-hidden="true" />
        {{ gainersLabel }}
      </h3>
      <ul v-if="gainers.length" class="mt-2 space-y-1">
        <li v-for="mover in gainers" :key="moverKey(mover)">
          <MoverRow :game="game" :mover="mover" :show-prev="showPrev" />
        </li>
      </ul>
      <p v-else class="text-muted-foreground mt-2 text-sm">No gainers.</p>
    </section>
    <section class="min-w-0">
      <h3
        class="text-destructive flex items-center gap-1.5 text-xs font-semibold tracking-wide uppercase"
      >
        <TrendingDown class="size-3.5" aria-hidden="true" />
        {{ losersLabel }}
      </h3>
      <ul v-if="losers.length" class="mt-2 space-y-1">
        <li v-for="mover in losers" :key="moverKey(mover)">
          <MoverRow :game="game" :mover="mover" :show-prev="showPrev" />
        </li>
      </ul>
      <p v-else class="text-muted-foreground mt-2 text-sm">No losers.</p>
    </section>
  </div>
</template>
