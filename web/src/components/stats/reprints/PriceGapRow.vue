<script setup lang="ts">
import { computed } from 'vue'
import ReprintCardLink from '@/components/stats/reprints/ReprintCardLink.vue'
import ReprintCardRow from '@/components/stats/reprints/ReprintCardRow.vue'
import { useCurrency } from '@/composables/useCurrency'
import type { PriceGapCard } from '@/lib/api'
import { formatRatio } from '@/lib/reprints'

// One card in "Widest price gaps": the dearest printing as the row's thumbnail and name, and
// the meta line naming BOTH printings — each set code linking to that exact printing — with
// each one's price (its cheaper of regular and foil). The figure is the dollar gap, with the
// high/low ratio as a chip.
const props = defineProps<{ game: string; gap: PriceGapCard }>()

const money = useCurrency()
const low = computed(() => money.formatUsd(props.gap.low_usd) ?? props.gap.low_usd)
const high = computed(() => money.formatUsd(props.gap.high_usd) ?? props.gap.high_usd)
const gapText = computed(() => money.formatUsd(props.gap.gap_usd) ?? props.gap.gap_usd)
const ratio = computed(() => formatRatio(props.gap.ratio))
const label = (set: string, number: string) => `${set.toUpperCase()} #${number}`
</script>

<template>
  <ReprintCardRow :game="game" :card="gap.high">
    <template #meta>
      <ReprintCardLink
        :game="game"
        :id="gap.low.id"
        class="hover:text-foreground underline-offset-2 hover:underline"
        :title="`${gap.low.set_name} #${gap.low.collector_number}`"
      >
        {{ label(gap.low.set_code, gap.low.collector_number) }}
      </ReprintCardLink>
      {{ low }}
      <span aria-hidden="true">{{ ' → ' }}</span
      ><span class="sr-only"> to </span>
      <ReprintCardLink
        :game="game"
        :id="gap.high.id"
        class="hover:text-foreground underline-offset-2 hover:underline"
        :title="`${gap.high.set_name} #${gap.high.collector_number}`"
      >
        {{ label(gap.high.set_code, gap.high.collector_number) }}
      </ReprintCardLink>
      {{ high }}
    </template>
    <template #value>
      <p class="text-sm font-semibold">{{ gapText }}</p>
      <p v-if="ratio" class="mt-0.5">
        <span
          class="bg-info/15 text-info rounded-md px-1.5 py-0.5 text-[0.65rem] leading-none font-semibold"
        >
          {{ ratio }}
        </span>
      </p>
    </template>
  </ReprintCardRow>
</template>
