<script setup lang="ts">
import { computed } from 'vue'
import SegmentedToggle from '@/components/shared/SegmentedToggle.vue'
import type { MoverMinPrice } from '@/lib/api'
import { MOVER_MIN_PRICE_OPTIONS, MOVER_RANK_OPTIONS, type MoverRank } from '@/lib/valueChange'

// The movers' ranking controls the collection landing's movers panel and the market trends
// page share, so the two offer the same switch with the same wording: `$ change | % change`,
// and — only while `%` is picked — the percentage lists' baseline floor (`$1+` … `$100+`, the
// API's `min_price`). The parent owns both values; changing the floor is the parent's new
// request, the ranking a client-side pick between lists every response carries.
const rank = defineModel<MoverRank>('rank', { required: true })
const minPrice = defineModel<MoverMinPrice>('minPrice', { required: true })

const FLOOR_OPTIONS = MOVER_MIN_PRICE_OPTIONS.map((opt) => ({
  value: String(opt.value),
  label: opt.label,
}))
// SegmentedToggle speaks strings; the floor is a number on the wire.
const floor = computed({
  get: () => String(minPrice.value),
  set: (value: string) => {
    const picked = MOVER_MIN_PRICE_OPTIONS.find((opt) => String(opt.value) === value)
    if (picked) minPrice.value = picked.value
  },
})
</script>

<template>
  <div class="flex max-w-full flex-wrap items-center gap-2">
    <SegmentedToggle v-model="rank" :options="MOVER_RANK_OPTIONS" label="Rank movers by" />
    <SegmentedToggle
      v-if="rank === 'pct'"
      v-model="floor"
      :options="FLOOR_OPTIONS"
      label="Minimum price at the start of the window"
    />
  </div>
</template>
