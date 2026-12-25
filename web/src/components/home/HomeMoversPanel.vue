<script setup lang="ts">
import { computed, ref, toRef } from 'vue'
import HomePanel from '@/components/home/HomePanel.vue'
import MoverRow from '@/components/shared/MoverRow.vue'
import { useCollectionMoversQuery } from '@/composables/useCollection'
import type { MoverWindow } from '@/lib/api'
import { collectionMoversLocation } from '@/lib/holdingInsights'
import { DEFAULT_MOVER_MIN_PRICE, changeWindowSentence } from '@/lib/valueChange'

// The week's biggest price moves among what the user owns, singles and sealed in one short list
// by size of the move. The collection page's "Biggest movers" panel has the windows, the ranking
// and the rest; this reads the same cached answer as that panel's opening state.
const props = defineProps<{
  game: string
  /** Hold the (rate-limited) read until the collection is known to have something in it. */
  waiting: boolean
}>()
const SHOWN = 6
const game = toRef(props, 'game')
const week = ref<MoverWindow>('week')
const query = useCollectionMoversQuery(game, week, ref(DEFAULT_MOVER_MIN_PRICE), {
  enabled: computed(() => !props.waiting),
})

const movers = computed(() => {
  const data = query.data.value
  if (!data) return []
  return [data.week, data.sealed.week]
    .flatMap((list) => [...list.gainers, ...list.losers])
    .sort((a, b) => Math.abs(Number(b.change_usd)) - Math.abs(Number(a.change_usd)))
    .slice(0, SHOWN)
})
</script>

<template>
  <HomePanel
    title="Movers in your collection"
    :to="collectionMoversLocation(game)"
    link-label="More movers"
    :pending="query.isPending.value"
    :error="query.isError.value && !query.data.value ? 'Couldn\'t load movers.' : null"
    :rows="SHOWN"
    @retry="query.refetch()"
  >
    <template v-if="movers.length">
      <p class="text-muted-foreground -mt-2 mb-2 text-xs">
        Price of one copy, {{ changeWindowSentence('week') }}
      </p>
      <ul class="space-y-1">
        <li v-for="mover in movers" :key="'product' in mover ? mover.product.id : mover.card.id">
          <MoverRow :game="game" :mover="mover" />
        </li>
      </ul>
    </template>
    <p v-else class="text-muted-foreground py-6 text-sm">
      Nothing you own has changed price in the last 7 days.
    </p>
  </HomePanel>
</template>
