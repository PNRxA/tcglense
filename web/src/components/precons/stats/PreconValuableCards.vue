<script setup lang="ts">
import { computed, ref } from 'vue'
import { RouterLink } from 'vue-router'
import PreconStatsCardRow from '@/components/precons/stats/PreconStatsCardRow.vue'
import { Button } from '@/components/ui/button'
import { useCurrency } from '@/composables/useCurrency'
import type { PreconValuableCard } from '@/lib/api'
import { moreDecks } from '@/lib/preconStats'
import { preconPath } from '@/lib/precons'

// The priciest printings precons ship, each priced at the finish the decks list it in (a foil
// chip when that's foil) with up to three of those decks linked and "+N more" for the rest.
// One copy's market price — never a deck's total. Ten rest on the page; "Show all" opens the
// rest the API sent.
const props = defineProps<{ game: string; cards: PreconValuableCard[] }>()

const money = useCurrency()
const COLLAPSED = 10
const expanded = ref(false)
const shown = computed(() => (expanded.value ? props.cards : props.cards.slice(0, COLLAPSED)))
const rowKey = (card: PreconValuableCard) => `${card.card.id}:${card.foil ? 'foil' : 'regular'}`
</script>

<template>
  <section class="bg-card rounded-xl border p-4 shadow-sm" aria-labelledby="precon-valuable">
    <h2 id="precon-valuable" class="text-base font-semibold">Most valuable cards in precons</h2>
    <p class="text-muted-foreground mt-0.5 text-xs">
      One copy's market price today, in the finish the deck ships it in.
    </p>
    <p v-if="!cards.length" class="text-muted-foreground mt-6 mb-2 text-sm">
      No priced card in any precon yet.
    </p>
    <template v-else>
      <ol class="mt-3 grid grid-cols-1 gap-x-8 md:grid-cols-2">
        <li v-for="item in shown" :key="rowKey(item)">
          <PreconStatsCardRow :game="game" :card="item.card">
            <template #meta>
              <span
                v-if="item.foil"
                class="bg-foil/15 text-foil shrink-0 rounded-md px-1.5 py-0.5 text-[0.65rem] leading-none font-semibold"
              >
                Foil
              </span>
            </template>
            <p class="text-muted-foreground mt-0.5 text-xs leading-relaxed">
              In
              <template v-for="(deck, index) in item.precons" :key="deck.slug">
                <template v-if="index > 0">, </template>
                <RouterLink
                  :to="preconPath(game, deck.slug)"
                  class="text-foreground hover:underline"
                >
                  {{ deck.name }}
                </RouterLink>
              </template>
              <template v-if="moreDecks(item) > 0"> +{{ moreDecks(item) }} more</template>
            </p>
            <template #aside>
              <p class="text-sm font-semibold tabular-nums">
                {{ money.formatUsd(item.price_usd) ?? '—' }}
              </p>
            </template>
          </PreconStatsCardRow>
        </li>
      </ol>
      <div v-if="cards.length > COLLAPSED" class="mt-3 flex justify-center">
        <Button variant="ghost" size="sm" :aria-expanded="expanded" @click="expanded = !expanded">
          {{ expanded ? 'Show fewer' : `Show all ${cards.length}` }}
        </Button>
      </div>
    </template>
  </section>
</template>
