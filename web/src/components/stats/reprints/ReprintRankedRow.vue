<script setup lang="ts">
import { computed } from 'vue'
import ReprintCardRow from '@/components/stats/reprints/ReprintCardRow.vue'
import { useCurrency } from '@/composables/useCurrency'
import type { ReprintCard } from '@/lib/api'
import { countOf, dayYear, formatDay, sinceLabel } from '@/lib/reprints'

// One card in a reprint ranking, worded for its list:
// - `printings` (most reprinted, basic lands): the printing count, with its sets and years;
// - `due` (due for a reprint): the newest printing's date — the fact the list is ordered by —
//   with a client-side "N years ago" beside it;
// - `single` (never reprinted): its one printing's price;
// - `reserved` (the Reserved List): the cheapest printing's price, labelled as such.
// The row's card is the NEWEST printing, while `cheapest_usd` is the cheapest *priced* printing
// (often a different one), so a price is always "from $X", never pinned to the thumbnail; an
// unpriced card reads "unpriced", never $0. The one exception is `single`: one printing, so the
// thumbnail *is* the priced printing.
const props = defineProps<{
  game: string
  entry: ReprintCard
  variant: 'printings' | 'due' | 'single' | 'reserved'
}>()

const money = useCurrency()
const price = computed(() =>
  props.entry.cheapest_usd == null ? null : money.formatUsd(props.entry.cheapest_usd),
)
const newestSet = computed(() => props.entry.card.set_code.toUpperCase())
const years = computed(() => {
  const first = dayYear(props.entry.first_printed)
  const last = dayYear(props.entry.last_printed)
  if (!first || !last) return first ?? last
  return first === last ? first : `${first}–${last}`
})
const meta = computed(() => {
  const e = props.entry
  switch (props.variant) {
    case 'printings':
      return [countOf(e.sets, 'set'), years.value].filter(Boolean).join(' · ')
    case 'due':
      return [price.value ? `from ${price.value}` : null, countOf(e.printings, 'printing')]
        .filter(Boolean)
        .join(' · ')
    case 'single':
      return [`${newestSet.value} #${e.card.collector_number}`, dayYear(e.last_printed)]
        .filter(Boolean)
        .join(' · ')
    case 'reserved':
      return e.printings === 1
        ? `1 printing · ${newestSet.value}`
        : `${countOf(e.printings, 'printing')} · newest ${newestSet.value}`
  }
  return ''
})
const lastPrinted = computed(() => formatDay(props.entry.last_printed))
const since = computed(() => sinceLabel(props.entry.last_printed, new Date()))
</script>

<template>
  <ReprintCardRow :game="game" :card="entry.card">
    <template #meta>{{ meta }}</template>
    <template #value>
      <template v-if="variant === 'printings'">
        <p class="text-sm font-semibold">{{ entry.printings.toLocaleString() }}</p>
        <p class="text-muted-foreground text-xs">
          {{ entry.printings === 1 ? 'printing' : 'printings' }}
        </p>
      </template>
      <template v-else-if="variant === 'due'">
        <p class="text-sm font-semibold">{{ lastPrinted ?? '—' }}</p>
        <p v-if="since" class="text-muted-foreground text-xs">{{ since }}</p>
      </template>
      <template v-else>
        <p class="text-sm font-semibold" :class="price ? '' : 'text-muted-foreground'">
          <template v-if="price">
            <span v-if="variant === 'reserved'" class="text-muted-foreground text-xs font-normal">
              from
            </span>
            {{ price }}
          </template>
          <template v-else>unpriced</template>
        </p>
        <p v-if="variant === 'reserved' && price" class="text-muted-foreground text-xs">
          cheapest printing
        </p>
      </template>
    </template>
  </ReprintCardRow>
</template>
