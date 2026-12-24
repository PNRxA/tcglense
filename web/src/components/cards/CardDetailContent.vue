<script setup lang="ts">
import { computed, toRef } from 'vue'
import CardBuyLinks from '@/components/cards/CardBuyLinks.vue'
import CardCombos from '@/components/cards/CardCombos.vue'
import CardLegalities from '@/components/cards/CardLegalities.vue'
import CardMetaList from '@/components/cards/CardMetaList.vue'
import CardPriceSummary from '@/components/cards/CardPriceSummary.vue'
import CardPrints from '@/components/cards/CardPrints.vue'
import CardReferenceLinks from '@/components/cards/CardReferenceLinks.vue'
import CardRulings from '@/components/cards/CardRulings.vue'
import CardTags from '@/components/cards/CardTags.vue'
import PriceChart from '@/components/cards/PriceChart.vue'
import CardDetailHeader from '@/components/cards/detail/CardDetailHeader.vue'
import CardDetailMedia from '@/components/cards/detail/CardDetailMedia.vue'
import CardDetailZones from '@/components/cards/detail/CardDetailZones.vue'
import CardOwnership from '@/components/cards/detail/CardOwnership.vue'
import CardRulesText from '@/components/cards/detail/CardRulesText.vue'
import CardDecks from '@/components/decks/CardDecks.vue'
import CardSealedProducts from '@/components/products/CardSealedProducts.vue'
import { Skeleton } from '@/components/ui/skeleton'
import { useCardQuery } from '@/composables/useCatalog'
import { getPriceHistory } from '@/lib/api'

// The body of a card's detail — image(s), rules text, prices + history, collection and
// wish-list count controls, other printings — shared verbatim by the full page
// (CardDetailView) and the browse-grid modal (CardDetailDialog). Page chrome (meta
// tags, breadcrumb/back link, the modal frame) stays with the callers; both fetch the
// same ['card', game, id] key, so the page and an overlay never double-fetch.
//
// Layout: a full-width header over CardDetailZones, which places the slots below in one to
// three columns by the width this body actually has. This component only says what goes in
// each zone; anything keyed off the route id alone mounts (and fetches) before the card loads.
const props = defineProps<{ game: string; id: string }>()
const game = toRef(props, 'game')
const id = toRef(props, 'id')

const cardQuery = useCardQuery(game, id)

const card = computed(() => cardQuery.data.value)
// "Not found" once the fetch has settled without a card — not merely on `isError`: a 2xx
// with an empty body resolves to `undefined` data with `isError` false, which would
// otherwise sit on the loading skeleton forever. `!isPending` = settled, so a pending
// cache-miss still shows the skeleton below.
const notFound = computed(
  () => cardQuery.isError.value || (!card.value && !cardQuery.isPending.value),
)
</script>

<template>
  <p v-if="notFound" class="text-destructive py-12">Card not found.</p>

  <template v-else>
    <CardDetailHeader :game="game" :card="card" />

    <CardDetailZones class="mt-6">
      <template #media>
        <CardDetailMedia :game="game" :card="card" />
      </template>

      <template #ownership>
        <CardOwnership v-if="card" :game="game" :card="card" />
        <Skeleton v-else class="h-40 w-full rounded-xl" />
      </template>

      <template #prices>
        <CardPriceSummary v-if="card" :card="card" />
        <Skeleton v-else class="h-24 w-full rounded-xl" />
      </template>

      <template #core>
        <template v-if="card">
          <CardRulesText :game="game" :card="card" />

          <!-- The full details list — everything the chips summarise and more. -->
          <div class="bg-card rounded-xl border p-4 shadow-sm">
            <h2 class="mb-3 text-sm font-semibold">Details</h2>
            <CardMetaList :game="game" :card="card" />
          </div>

          <!-- Per-format legality, Scryfall-style (issue #557). Rides the card payload
            (no extra fetch); renders nothing for a card with no legality data. -->
          <CardLegalities :card="card" />
        </template>
        <template v-else>
          <Skeleton class="h-24 w-full rounded-xl" />
          <Skeleton class="h-40 w-full rounded-xl" />
        </template>

        <!-- What this card does and what its artwork depicts, as community Tagger labels —
          each a link to the `otag:` / `art:` search for it. Each renders nothing when the
          card carries no tags of its kind. -->
        <CardTags :game="game" :id="id" kind="oracle" />
        <CardTags :game="game" :id="id" kind="art" />
      </template>

      <template #market>
        <!-- Price history over time. `toggleable` adds the legend key — regular, foil and, on a
          printing priced in it, etched — so any line can be switched off; `game` overlays
          set-release markers. -->
        <PriceChart
          :query-key="['card-prices', game, id]"
          :fetcher="(range) => getPriceHistory(game, id, range)"
          :game="game"
          toggleable
        />

        <!-- This card's other printings (same gameplay object, issue #63); renders nothing
          when there are none. -->
        <CardPrints :game="game" :id="id" />

        <!-- Outbound "buy this card" links, grouped by region (issue #175). -->
        <CardBuyLinks v-if="card" :game="game" :card="card" />
      </template>

      <template #more>
        <!-- The card's "Notes and Rules Information" (rulings, issue #522). -->
        <CardRulings :game="game" :id="id" :card-name="card?.name" />

        <!-- The combos this card is a piece of (issue #683) — curated interactions, not
          anything read off its rules text. -->
        <CardCombos :game="game" :id="id" />

        <!-- Which decks hold this card: the signed-in user's own (any printing, with a
          note when it's a different printing) and the published precons. -->
        <CardDecks :game="game" :id="id" />

        <!-- Which sealed products this card is found in / can be pulled from / may be in. -->
        <CardSealedProducts :game="game" :id="id" />

        <!-- The card's reference pages (Gatherer / EDHREC, issue #686). -->
        <CardReferenceLinks v-if="card" :game="game" :card="card" />
      </template>
    </CardDetailZones>
  </template>
</template>
