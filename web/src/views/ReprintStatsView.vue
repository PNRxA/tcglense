<script setup lang="ts">
import { computed, toRef } from 'vue'
import { Info } from '@lucide/vue'
import PriceGapRow from '@/components/stats/reprints/PriceGapRow.vue'
import ReprintRankedRow from '@/components/stats/reprints/ReprintRankedRow.vue'
import ReprintSection from '@/components/stats/reprints/ReprintSection.vue'
import ReprintSkeleton from '@/components/stats/reprints/ReprintSkeleton.vue'
import ReprintSummary from '@/components/stats/reprints/ReprintSummary.vue'
import StatsSubpageHeader from '@/components/stats/StatsSubpageHeader.vue'
import StatsUnknownGame from '@/components/stats/StatsUnknownGame.vue'
import { useCurrency } from '@/composables/useCurrency'
import { useReprintStats } from '@/composables/useReprintStats'
import { useStatsSubpage } from '@/composables/useStatsSubpage'
import type { PriceGapCard, ReprintCard } from '@/lib/api'
import { isNotFound } from '@/lib/pageMeta'
import { countOf, topOfLine } from '@/lib/reprints'

// The reprint watch: catalog-wide reprint statistics for one game — the most reprinted cards,
// reprinted cards gone longest without a printing, cards never reprinted, the Reserved List and
// the widest price gaps between printings, with basic lands ranked apart. Public, no
// parameters, the same for every visitor. Every figure is the API's (`handlers/catalog/reprints`);
// this page only words them, and its "what counts" note restates the API's printing rule.
const props = defineProps<{ game: string }>()
const game = toRef(props, 'game')
const query = useReprintStats(game)
const notFound = computed(() => isNotFound(query.error.value))
const { page, gameName, unknownGame } = useStatsSubpage(game, 'reprints', notFound)
const stats = computed(() => query.data.value ?? null)

const money = useCurrency()
const floor = computed(() => {
  const raw = stats.value?.due_for_reprint.min_price_usd ?? null
  return raw ? (money.formatUsd(raw) ?? raw) : null
})
const cardKey = (entry: ReprintCard) => entry.card.id
const gapKey = (gap: PriceGapCard) => gap.high.id
const gapsLine = computed(() => {
  const gaps = stats.value?.price_gaps
  if (!gaps) return null
  const line = topOfLine(gaps.top.length, gaps.eligible, 'card')
  if (!line || gaps.implausible <= 0) return line
  return `${line} · ${countOf(gaps.implausible, 'card')} left out as likely bad price data`
})
</script>

<template>
  <div class="mx-auto max-w-page px-4 pt-6 pb-10">
    <StatsSubpageHeader :game="game" :game-name="gameName" :page="page" />

    <StatsUnknownGame v-if="unknownGame" :game="game" />
    <ReprintSkeleton v-else-if="query.isPending.value" />
    <p v-else-if="query.isError.value || !stats" class="text-destructive py-12">
      Couldn't load reprint statistics. Please retry.
    </p>
    <div v-else class="space-y-6">
      <ReprintSummary :stats="stats" />
      <p class="text-muted-foreground flex gap-2 text-xs leading-relaxed">
        <Info class="mt-0.5 size-3.5 shrink-0" aria-hidden="true" />
        <span>
          A printing is one paper card as the catalog lists it: promos and Secret Lair count; a
          foil-only ★ variant is part of its base printing; oversized cards, tokens, art series and
          memorabilia don't count. A price is one copy at the printing's cheaper of regular and
          foil; unpriced printings are left out of every price, never counted as zero.
        </span>
      </p>
      <!-- Columns off the lists' own width: three once each still fits a price beside a name. -->
      <div class="@container">
        <div class="grid items-start gap-4 @2xl:grid-cols-2 @min-[68rem]:grid-cols-3">
          <ReprintSection
            title="Most reprinted"
            caption="Cards with the most printings, basic lands aside."
            :items="stats.most_reprinted.top"
            :item-key="cardKey"
            :count-line="
              topOfLine(
                stats.most_reprinted.top.length,
                stats.most_reprinted.reprinted,
                'reprinted card',
              )
            "
            empty-text="No card has been reprinted yet."
          >
            <template #row="{ item }">
              <ReprintRankedRow :game="game" :entry="item" variant="printings" />
            </template>
          </ReprintSection>
          <ReprintSection
            title="Due for a reprint"
            :caption="`Reprinted cards whose newest printing is oldest, from ${floor} at the cheapest printing. The Reserved List can't be reprinted, so it's left out.`"
            :items="stats.due_for_reprint.top"
            :item-key="cardKey"
            :count-line="
              topOfLine(stats.due_for_reprint.top.length, stats.due_for_reprint.eligible, 'card')
            "
            :empty-text="`No reprinted card from ${floor} yet.`"
          >
            <template #row="{ item }">
              <ReprintRankedRow :game="game" :entry="item" variant="due" />
            </template>
          </ReprintSection>
          <ReprintSection
            title="Never reprinted"
            :caption="`Cards with a single printing, from ${floor}, dearest first. The Reserved List is left out.`"
            :items="stats.never_reprinted.top"
            :item-key="cardKey"
            :count-line="
              topOfLine(stats.never_reprinted.top.length, stats.never_reprinted.eligible, 'card')
            "
            :empty-text="`No single-printing card from ${floor}.`"
          >
            <template #row="{ item }">
              <ReprintRankedRow :game="game" :entry="item" variant="single" />
            </template>
          </ReprintSection>
          <ReprintSection
            title="The Reserved List"
            caption="Cards Wizards has promised never to reprint, dearest first by their cheapest printing."
            :items="stats.reserved_list.top"
            :item-key="cardKey"
            :count-line="
              topOfLine(stats.reserved_list.top.length, stats.reserved_list.priced, 'priced card')
            "
            :empty-text="
              stats.reserved_list.cards > 0
                ? 'No Reserved List card has a price yet.'
                : 'No Reserved List cards in the catalog.'
            "
          >
            <template #row="{ item }">
              <ReprintRankedRow :game="game" :entry="item" variant="reserved" />
            </template>
          </ReprintSection>
          <ReprintSection
            title="Widest price gaps"
            caption="The biggest dollar gap between a card's cheapest and dearest priced printings."
            :items="stats.price_gaps.top"
            :item-key="gapKey"
            :count-line="gapsLine"
            empty-text="No card has two printings priced apart yet."
          >
            <template #row="{ item }">
              <PriceGapRow :game="game" :gap="item" />
            </template>
          </ReprintSection>
          <ReprintSection
            title="Basic lands"
            caption="Ranked on their own, so they don't swamp the lists above."
            :items="stats.basic_lands.top"
            :item-key="cardKey"
            :count-line="
              `${countOf(stats.basic_lands.cards, 'basic land')}, ` +
              `${countOf(stats.basic_lands.printings, 'printing')} in all`
            "
            empty-text="No basic lands in the catalog."
          >
            <template #row="{ item }">
              <ReprintRankedRow :game="game" :entry="item" variant="printings" />
            </template>
          </ReprintSection>
        </div>
      </div>
    </div>
  </div>
</template>
