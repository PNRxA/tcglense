<script setup lang="ts">
import { computed, toRef } from 'vue'
import PageBreadcrumbs from '@/components/PageBreadcrumbs.vue'
import UpdatingCue from '@/components/cards/UpdatingCue.vue'
import BrowseFrame from '@/components/cards/BrowseFrame.vue'
import BrowseHeader from '@/components/cards/BrowseHeader.vue'
import CardGrid from '@/components/cards/CardGrid.vue'
import CardGridSkeleton from '@/components/cards/CardGridSkeleton.vue'
import CardExportMenu from '@/components/cards/CardExportMenu.vue'
import CardSizeMenu from '@/components/cards/CardSizeMenu.vue'
import CardSortMenu from '@/components/cards/CardSortMenu.vue'
import { searchErrorMessage, useCardSearch } from '@/composables/useCardSearch'
import { CARD_PAGE_SIZE, useAllCardsQuery, useGameName } from '@/composables/useCatalog'
import { useClampPage } from '@/composables/useClampPage'
import { useOwnedCounts } from '@/composables/useCollection'
import { useWishlistCounts } from '@/composables/useWishlist'
import { ALL_CARDS_DEFAULT_SORT, ALL_CARDS_SORT_OPTIONS } from '@/lib/cardSort'
import { usePageMeta } from '@/lib/seo'

const props = defineProps<{ game: string }>()
const game = toRef(props, 'game')

// Page, search and sort live in the URL query, so they survive opening a card and
// pressing Back. Switching games routes to a fresh URL, so it starts clean.
const { page, searchInput, query, sort } = useCardSearch(
  ALL_CARDS_DEFAULT_SORT,
  ALL_CARDS_SORT_OPTIONS.map((option) => option.value),
)

const gameName = useGameName(game)

usePageMeta({
  title: () => `All ${gameName.value} cards`,
  description: () =>
    `Search and browse every ${gameName.value} card tracked on TCGLense, with current prices.`,
  canonicalPath: () => `/cards/${game.value}/cards`,
})

const cardsQuery = useAllCardsQuery(game, {
  page,
  query,
  sort,
  defaultSort: ALL_CARDS_DEFAULT_SORT,
})

const cards = computed(() => cardsQuery.data.value?.data ?? [])
const total = computed(() => cardsQuery.data.value?.total ?? 0)
// Owned-count badges for signed-in users, overlaid on the grid below.
const { ownership } = useOwnedCounts(game, cards)
// Wish-list wanted counts for the same cards — a Heart chip flags wishlisted cards (#364).
const { ownership: wishlistOwnership } = useWishlistCounts(game, cards)
// A malformed search query comes back as 422; surface its message inline.
const searchError = computed(() => searchErrorMessage(cardsQuery.error.value))

useClampPage(page, () => ({
  ready: cardsQuery.isSuccess.value,
  total: total.value,
  pageSize: CARD_PAGE_SIZE,
}))
</script>

<template>
  <div class="mx-auto max-w-page px-4 pt-6 pb-10">
    <PageBreadcrumbs
      :items="[
        { label: 'Cards', to: '/cards' },
        { label: gameName, to: `/cards/${game}` },
        { label: 'All cards' },
      ]"
    />
    <BrowseHeader title="All cards" />

    <BrowseFrame
      v-model:search="searchInput"
      v-model:page="page"
      placeholder="Search — name, c:r, t:goblin…"
      :page-size="CARD_PAGE_SIZE"
      :total="total"
      :loading="cardsQuery.isPlaceholderData.value"
      :has-results="cards.length > 0 && !cardsQuery.isError.value"
      :game="game"
    >
      <template #actions>
        <CardSortMenu v-model="sort" :options="ALL_CARDS_SORT_OPTIONS" />
        <CardSizeMenu compact />
        <CardExportMenu
          compact
          :game="game"
          :query="query"
          :sort="sort"
          :default-sort="ALL_CARDS_DEFAULT_SORT"
          :total="total"
          :disabled="!cards.length"
        />
      </template>

      <template #count>
        <template v-if="cardsQuery.isFetching.value && !cards.length">Searching…</template>
        <!-- Refetching over stale results (page/filter change held by keepPreviousData):
             an honest in-flight cue rather than silently showing the old total. -->
        <UpdatingCue
          v-else-if="cardsQuery.isFetching.value && cardsQuery.isPlaceholderData.value"
        />
        <template v-else
          >{{ total.toLocaleString() }} {{ total === 1 ? 'card' : 'cards' }}</template
        >
        <span v-if="query" class="text-muted-foreground font-normal"> matching “{{ query }}”</span>
      </template>

      <CardGridSkeleton v-if="cardsQuery.isPending.value" />
      <p v-else-if="cardsQuery.isError.value" class="text-destructive py-12">
        {{ searchError ?? "Couldn't load cards. Please retry." }}
      </p>
      <p v-else-if="!cards.length" class="text-muted-foreground py-12">No cards found.</p>
      <CardGrid
        v-else
        :game="game"
        :cards="cards"
        :ownership="ownership"
        :wishlist="wishlistOwnership"
      />
    </BrowseFrame>
  </div>
</template>
