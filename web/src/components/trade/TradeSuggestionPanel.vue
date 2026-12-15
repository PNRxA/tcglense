<script setup lang="ts">
import { computed } from 'vue'
import { ArrowLeftRight, Info } from '@lucide/vue'
import TradeLineRow from '@/components/trade/TradeLineRow.vue'
import { useCurrency } from '@/composables/useCurrency'
import type { TradeMatches, TradePick } from '@/lib/api'
import {
  noSuggestionMessage,
  noSuggestionReason,
  tradeBothWaysNote,
  tradeCappedNote,
  tradeVerdict,
} from '@/lib/trade'

// The suggested trade (top of the trade page): what you'd receive beside what you'd give, the
// two totals, the difference and whom it favours. With no suggestion, why not — every
// sentence comes from `lib/trade.ts`, so the panel only lays it out.
const props = defineProps<{ game: string; matches: TradeMatches; friend: string }>()
const money = useCurrency()

const suggestion = computed(() => props.matches.suggestion)
const verdict = computed(() =>
  suggestion.value ? tradeVerdict(suggestion.value, money.formatUsd, props.friend) : null,
)
const emptyMessage = computed(() =>
  noSuggestionMessage(noSuggestionReason(props.matches), props.friend),
)
const cappedNote = computed(() => (suggestion.value ? tradeCappedNote(suggestion.value) : null))
const bothWaysNote = computed(() => tradeBothWaysNote(props.matches))
const roundedTo = computed(() => {
  const cents = suggestion.value?.resolution_cents ?? 1
  return cents > 1 ? money.formatUsd((cents / 100).toFixed(2)) : null
})

const columns = computed(() =>
  suggestion.value
    ? [
        { key: 'receive', title: 'You receive', pick: suggestion.value.receive },
        { key: 'give', title: 'You give', pick: suggestion.value.give },
      ]
    : [],
)

function pickTotal(pick: TradePick): string {
  const copies = `${pick.copies} ${pick.copies === 1 ? 'copy' : 'copies'}`
  return `${copies} · ${money.formatUsd(pick.total_usd) ?? `$${pick.total_usd}`}`
}
</script>

<template>
  <section class="rounded-xl border p-4 sm:p-5" aria-labelledby="trade-suggestion-heading">
    <div class="mb-3 flex flex-wrap items-center justify-between gap-2">
      <h2 id="trade-suggestion-heading" class="flex items-center gap-2 text-lg font-semibold">
        <ArrowLeftRight class="size-5" aria-hidden="true" /> Suggested trade
      </h2>
      <span
        v-if="verdict"
        class="rounded-md px-2 py-0.5 text-xs font-semibold"
        :class="
          verdict.tone === 'success' ? 'bg-success/15 text-success' : 'bg-warning/15 text-warning'
        "
        data-testid="trade-verdict"
      >
        {{ verdict.title }}
      </span>
    </div>

    <p
      v-if="!suggestion"
      class="text-muted-foreground py-6 text-sm"
      data-testid="trade-no-suggestion"
    >
      {{ emptyMessage }}
    </p>

    <template v-else>
      <div class="grid gap-5 md:grid-cols-2 md:gap-6">
        <div v-for="column in columns" :key="column.key" :data-testid="`trade-pick-${column.key}`">
          <h3 class="text-muted-foreground mb-1 text-xs font-medium tracking-wide uppercase">
            {{ column.title }}
          </h3>
          <ul>
            <li v-for="row in column.pick.data" :key="`${row.card.id}:${row.finish}`">
              <TradeLineRow :game="game" :line="row" />
            </li>
          </ul>
          <p class="mt-2 border-t pt-2 text-right text-sm font-semibold tabular-nums">
            {{ pickTotal(column.pick) }}
          </p>
        </div>
      </div>

      <p v-if="verdict" class="mt-3 text-sm" data-testid="trade-verdict-detail">
        {{ verdict.detail }}
      </p>
      <p v-if="cappedNote" class="text-muted-foreground mt-1 text-xs">{{ cappedNote }}</p>
      <p
        v-if="bothWaysNote"
        class="text-muted-foreground mt-1 text-xs"
        data-testid="trade-both-ways"
      >
        {{ bothWaysNote }}
      </p>
      <p v-if="roundedTo" class="text-muted-foreground mt-1 text-xs">
        Prices were weighed to the nearest {{ roundedTo }} to find this; the totals above are exact.
      </p>
    </template>

    <p class="text-muted-foreground mt-4 flex gap-2 text-xs">
      <Info class="mt-0.5 size-3.5 shrink-0" aria-hidden="true" />
      <span>
        A suggestion, not an offer: {{ friend }}’s collection is everything they hold, not a trade
        binder, and prices are market estimates. Check with them before you swap.
      </span>
    </p>
  </section>
</template>
