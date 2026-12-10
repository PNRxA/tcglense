<script setup lang="ts">
import CardTile from '@/components/cards/CardTile.vue'
import DeckNameChips from '@/components/decks/DeckNameChips.vue'
import { useCurrency } from '@/composables/useCurrency'
import type { NeededCard } from '@/lib/api'
import { neededEntryPrice } from '@/lib/neededCost'

// A shortfall as a card grid: each missing card's tile with a "need N" badge, the "want N ·
// own N" line, what the missing copies cost, and (for decks) which decks want it. Shared by
// the decks' shopping list (`DeckNeededView`) and a precon's "to finish" panel (issue #762),
// which both read the needed fold's own `NeededCard` rows — so the markup is written once and
// only the wording, which depends on what is asking, comes from the caller.
defineProps<{
  game: string
  entries: NeededCard[]
  /** The line under a tile ("want 2 · own 1", "deck runs 2 · own 1"). */
  wantLine: (entry: NeededCard) => string
  /** The "need N" badge's explanation. */
  needTitle: (entry: NeededCard) => string
  /** The price line's explanation. */
  priceTitle: (entry: NeededCard) => string
}>()

const money = useCurrency()
</script>

<template>
  <div class="grid grid-cols-2 gap-4 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5">
    <div v-for="entry in entries" :key="entry.card.id">
      <CardTile :game="game" :card="entry.card">
        <template #badge>
          <span
            class="bg-primary text-primary-foreground absolute top-1.5 right-1.5 z-20 inline-flex cursor-default items-center gap-0.5 rounded-md px-1.5 py-0.5 text-xs font-medium shadow select-none"
            :title="needTitle(entry)"
          >
            need {{ entry.needed }}
          </span>
        </template>
      </CardTile>
      <p class="text-muted-foreground mt-1 text-xs tabular-nums">
        {{ wantLine(entry) }}
      </p>
      <!-- What the missing copies cost as held, then at the cheapest printing when that's
        less; an unpriced card says nothing rather than $0. -->
      <p
        v-if="neededEntryPrice(entry, money.formatUsd)"
        class="text-muted-foreground mt-0.5 text-xs tabular-nums"
        :title="priceTitle(entry)"
      >
        {{ neededEntryPrice(entry, money.formatUsd) }}
      </p>
      <!-- Which decks want this card (issue #499) — none for a precon's list. -->
      <DeckNameChips v-if="entry.decks.length" :game="game" :decks="entry.decks" />
    </div>
  </div>
</template>
