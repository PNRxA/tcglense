<script setup lang="ts">
import { computed, toRef } from 'vue'
import { Info } from '@lucide/vue'
import PageBreadcrumbs from '@/components/PageBreadcrumbs.vue'
import PriceGapRow from '@/components/stats/reprints/PriceGapRow.vue'
import ReprintRankedRow from '@/components/stats/reprints/ReprintRankedRow.vue'
import ReprintSection from '@/components/stats/reprints/ReprintSection.vue'
import ReprintSkeleton from '@/components/stats/reprints/ReprintSkeleton.vue'
import ReprintSummary from '@/components/stats/reprints/ReprintSummary.vue'
import { useGameName, useUnknownGame } from '@/composables/useCatalog'
import { useCurrency } from '@/composables/useCurrency'
import { useReprintStats } from '@/composables/useReprintStats'
import type { PriceGapCard, ReprintCard } from '@/lib/api'
import { countOf, reprintsPath, topOfLine } from '@/lib/reprints'
import { usePageMeta } from '@/lib/seo'
import { trendsPath } from '@/lib/trends'

// The reprint watch: catalog-wide reprint statistics for one game — the most reprinted cards,
// reprinted cards gone longest without a printing, cards never reprinted, the Reserved List and
// the widest price gaps between printings, with basic lands ranked apart. Public, no
// parameters, the same for every visitor. Every figure is the API's (`handlers/catalog/reprints`);
// this page only words them, and its "what counts" note restates the API's printing rule.
const props = defineProps<{ game: string }>()
const game = toRef(props, 'game')
const gameName = useGameName(game)
const unknownGame = useUnknownGame(game)
const query = useReprintStats(game)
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

usePageMeta({
  title: () => `${gameName.value} reprint watch`,
  description: () =>
    `${gameName.value} reprint statistics — the most reprinted cards, cards due for a ` +
    `reprint or never reprinted, the Reserved List and its cost, and the widest price gaps ` +
    `between printings of one card.`,
  canonicalPath: () => (unknownGame.value ? undefined : reprintsPath(game.value)),
  noindex: () => unknownGame.value,
})
</script>

<template>
  <div class="mx-auto max-w-6xl px-4 py-10">
    <PageBreadcrumbs
      :items="[{ label: `${gameName} market trends`, to: trendsPath(game) }, { label: 'Reprints' }]"
    />
    <header class="mb-6">
      <h1 class="text-3xl font-semibold tracking-tight">{{ gameName }} reprint watch</h1>
      <p class="text-muted-foreground mt-2 text-sm">
        Which cards keep coming back, which haven't in years, and what the Reserved List costs.
      </p>
    </header>

    <ReprintSkeleton v-if="query.isPending.value" />
    <p v-else-if="unknownGame" class="text-destructive py-12">
      There's no game called “{{ game }}” in the catalog.
    </p>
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
      <div class="grid gap-6 lg:grid-cols-2 lg:items-start">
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
</template>
