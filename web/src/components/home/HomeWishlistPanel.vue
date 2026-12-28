<script setup lang="ts">
import { computed, ref, toRef } from 'vue'
import { Heart, Layers, ScanLine } from '@lucide/vue'
import { RouterLink } from 'vue-router'
import CardImage from '@/components/cards/CardImage.vue'
import HomePanel from '@/components/home/HomePanel.vue'
import HoldingStatList from '@/components/shared/HoldingStatList.vue'
import { buttonVariants } from '@/components/ui/button'
import { Skeleton } from '@/components/ui/skeleton'
import { useCurrency } from '@/composables/useCurrency'
import { useDetailModalLink } from '@/composables/useDetailModalLink'
import {
  useWishlistProductSummaryQuery,
  useWishlistQuery,
  useWishlistSummaryQuery,
} from '@/composables/useWishlist'
import { COLLECTION_DEFAULT_SORT } from '@/lib/cardSort'
import { sumUsd } from '@/lib/money'
import { scanRoute } from '@/lib/scanDestination'

// What the wish list would cost, cards and sealed together, and the cards last touched on it.
// The three reads are the wish-list pages' own (the list is the browse page's opening one), so
// they share its cache entries — and its rule that an edit made in place leaves the list as it
// is until the next visit.
const props = defineProps<{ game: string }>()
const SHOWN = 6
const game = toRef(props, 'game')
const money = useCurrency()
const { hrefFor, onActivate, warm } = useDetailModalLink()

const cardsQuery = useWishlistSummaryQuery(game)
const productsQuery = useWishlistProductSummaryQuery(game)
const listQuery = useWishlistQuery(game, ref(1), ref(''), ref(COLLECTION_DEFAULT_SORT))
const queries = [cardsQuery, productsQuery, listQuery]

// All or nothing: a total missing one kind would be a wrong number, not a partial one.
const failed = computed(() => queries.some((query) => query.isError.value && !query.data.value))
const pending = computed(() => !failed.value && queries.some((query) => !query.data.value))
function retry() {
  for (const query of queries) if (query.isError.value) void query.refetch()
}

const cards = computed(() => cardsQuery.data.value)
const products = computed(() => productsQuery.data.value)
const isEmpty = computed(
  () => !((cards.value?.unique_cards ?? 0) + (products.value?.unique_products ?? 0)),
)
const cost = computed(() =>
  money.formatUsd(sumUsd(cards.value?.total_value_usd, products.value?.total_value_usd)),
)
const stats = computed(() => [
  { label: 'Cards wanted', value: cards.value?.total_cards.toLocaleString() },
  // Most lists hold no sealed: say nothing rather than 0.
  {
    label: 'Sealed wanted',
    value: products.value?.total_products ? products.value.total_products.toLocaleString() : null,
  },
])
const recent = computed(() => (listQuery.data.value?.data ?? []).slice(0, SHOWN))
</script>

<template>
  <HomePanel
    title="Your wish list"
    :to="`/wishlist/${game}`"
    link-label="Open your wish list"
    :pending="pending"
    :error="failed ? 'Couldn\'t load your wish list.' : null"
    @retry="retry"
  >
    <template #loading>
      <div aria-hidden="true">
        <Skeleton class="h-12 w-56 max-w-full" />
        <div class="mt-4 grid grid-cols-4 gap-3 sm:grid-cols-6 xl:grid-cols-4">
          <Skeleton
            v-for="n in SHOWN"
            :key="n"
            class="aspect-[61/85] w-full"
            :class="{ 'max-sm:hidden xl:hidden': n > 4 }"
          />
        </div>
      </div>
    </template>

    <div v-if="isEmpty" class="flex flex-1 flex-col items-start justify-center gap-4 py-4">
      <p class="text-muted-foreground flex items-center gap-2 text-sm">
        <Heart class="size-4 shrink-0" aria-hidden="true" />
        Nothing on it yet. Add the cards you want and see what they would cost.
      </p>
      <div class="flex flex-wrap gap-2">
        <RouterLink
          :to="scanRoute({ kind: 'wishlist' })"
          :class="buttonVariants({ variant: 'outline' })"
          class="max-md:h-11"
        >
          <ScanLine aria-hidden="true" />
          Scan cards
        </RouterLink>
        <RouterLink
          :to="`/cards/${game}`"
          :class="buttonVariants({ variant: 'outline' })"
          class="max-md:h-11"
        >
          <Layers aria-hidden="true" />
          Browse cards
        </RouterLink>
      </div>
    </div>

    <template v-else>
      <div class="flex flex-wrap items-end justify-between gap-x-8 gap-y-3">
        <p v-if="cost" class="text-muted-foreground text-sm">
          <span
            class="font-heading text-foreground block text-2xl font-bold tracking-tight tabular-nums"
            >{{ cost }}</span
          >
          to buy it all
        </p>
        <p v-else class="text-muted-foreground text-sm">Nothing on it has a price yet.</p>
        <HoldingStatList :items="stats" size="sm" />
      </div>
      <template v-if="recent.length">
        <h3 class="text-muted-foreground mt-4 mb-2 text-xs">Recently updated</h3>
        <ul class="grid grid-cols-4 gap-3 sm:grid-cols-6 xl:grid-cols-4">
          <li
            v-for="({ card }, i) in recent"
            :key="card.id"
            :class="{ 'max-sm:hidden xl:hidden': i >= 4 }"
          >
            <a
              :href="hrefFor('card', game, card.id)"
              :title="card.name"
              :aria-label="card.name"
              class="focus-visible:ring-ring/50 block rounded-[4.76%_/_3.42%] transition-opacity outline-none hover:opacity-85 focus-visible:ring-3"
              @click="onActivate($event, 'card', game, card.id)"
              @pointerenter="warm('card')"
              @focusin="warm('card')"
            >
              <CardImage
                :game="game"
                :id="card.id"
                :name="card.name"
                :has-image="card.has_image"
                size="small"
              />
            </a>
          </li>
        </ul>
      </template>
    </template>
  </HomePanel>
</template>
