<script setup lang="ts">
import { computed } from 'vue'
import { useCurrency } from '@/composables/useCurrency'
import type { ReprintStats } from '@/lib/api'
import { countOf } from '@/lib/reprints'

// The reprint watch's headline tiles — every figure the API's own exact total (never a count of
// the listed rows). The Reserved List tile is the one with a trap: its total sums only the
// PRICED cards, one copy each at the cheapest priced printing, so the unpriced count is said
// out loud as "not counted", never folded in as $0.
const props = defineProps<{ stats: ReprintStats }>()

const money = useCurrency()
const reserved = computed(() => props.stats.reserved_list)
// With no priced card there is no total to show — a dash, never a $0.00 headline.
const reservedTotal = computed(() =>
  reserved.value.priced > 0 ? (money.formatUsd(reserved.value.total_usd) ?? '—') : '—',
)
const floor = computed(
  () =>
    money.formatUsd(props.stats.due_for_reprint.min_price_usd) ??
    props.stats.due_for_reprint.min_price_usd,
)
const reservedNote = computed(() => {
  const r = reserved.value
  const base = `${countOf(r.cards, 'card')} · one copy of each priced card at its cheapest printing`
  return r.unpriced > 0 ? `${base}; ${r.unpriced.toLocaleString()} unpriced, not counted` : base
})
const tiles = computed(() => [
  {
    label: 'Cards reprinted',
    value: props.stats.most_reprinted.reprinted.toLocaleString(),
    note:
      `of ${countOf(props.stats.most_reprinted.cards, 'card')}, ` +
      `${countOf(props.stats.most_reprinted.printings, 'printing')} in all`,
  },
  {
    label: 'Due for a reprint',
    value: props.stats.due_for_reprint.eligible.toLocaleString(),
    note: `reprinted cards from ${floor.value}, Reserved List aside`,
  },
  {
    label: 'Never reprinted',
    value: props.stats.never_reprinted.eligible.toLocaleString(),
    note: `single-printing cards from ${floor.value}`,
  },
  { label: 'Reserved List', value: reservedTotal.value, note: reservedNote.value },
])
</script>

<template>
  <dl class="grid grid-cols-2 gap-3 lg:grid-cols-4">
    <div v-for="tile in tiles" :key="tile.label" class="bg-card rounded-xl border p-4 shadow-sm">
      <dt class="text-muted-foreground text-xs font-medium tracking-wide uppercase">
        {{ tile.label }}
      </dt>
      <dd class="mt-1">
        <p class="text-2xl font-semibold tracking-tight tabular-nums">{{ tile.value }}</p>
        <p class="text-muted-foreground mt-1 text-xs tabular-nums">{{ tile.note }}</p>
      </dd>
    </div>
  </dl>
</template>
