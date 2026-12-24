<script setup lang="ts">
import { computed } from 'vue'
import PageBreadcrumbs from '@/components/PageBreadcrumbs.vue'
import HoldingsBrowse from '@/components/cards/HoldingsBrowse.vue'
import CardExportMenu from '@/components/cards/CardExportMenu.vue'
import BuyListDialog from '@/components/wishlist/BuyListDialog.vue'
import CardGridSkeleton from '@/components/cards/CardGridSkeleton.vue'
import CollectionSignInPrompt from '@/components/collection/CollectionSignInPrompt.vue'
import {
  useWishlistCounts,
  useWishlistDropsQuery,
  useWishlistQuery,
  useWishlistSubtypesQuery,
  useWishlistSummaryQuery,
} from '@/composables/useWishlist'
import { useHoldingsBrowse } from '@/composables/useHoldingsBrowse'
import { toSortParam } from '@/lib/cardSort'
import { copiesFilterParams } from '@/lib/holdingsFilter'
import { useAuthStore } from '@/stores/auth'

// Wishlisted cards for a game, either the whole wish list (`/wishlist/:game/cards`) or
// scoped to one set (`/wishlist/:game/sets/:code`) — CollectionBrowseView's twin (issue
// #167), with "ownership" meaning wish-list membership throughout: the badges show
// wanted counts, and a ghost is a card *not on the list*. The two routes share this
// view; `code` is the only difference (undefined = all cards).
//
// The reactive engine is `useHoldingsBrowse` and the page under the breadcrumbs is
// `HoldingsBrowse.vue`, both shared with CollectionBrowseView; this file is only what makes it
// the wish list: the 'wanted' noun, no bulk slice (a shopping list only cares about cost), the
// collection-counts overlay behind the quick-add chips and the "show owned" ribbon (issue
// #213), and "Buy all".
const props = defineProps<{ game: string; code?: string }>()
const auth = useAuthStore()

const browse = useHoldingsBrowse(props, {
  basePath: '/wishlist',
  useListQuery: useWishlistQuery,
  useDropsQuery: useWishlistDropsQuery,
  useSubtypesQuery: useWishlistSubtypesQuery,
  useSummaryQuery: useWishlistSummaryQuery,
  useCounts: useWishlistCounts,
  completionNoun: 'wanted',
  enableCollectionCounts: true,
  enableWishlistHearts: true,
  copy: {
    title: ({ scoped, setName, gameName }) =>
      scoped ? `${setName} — your ${gameName} wish list` : `Your ${gameName} wish list cards`,
    ownSearchPlaceholder: 'Search your wish list — name, c:r, t:goblin…',
    ownLoadingLabel: 'Loading your wish list…',
    ownErrorMessage: "Couldn't load your wish list. Please retry.",
  },
})

const { setCode, scoped, gameName, showGhosts, includeRelated, grouped, heading } = browse
const { query, sort, defaultSort, copiesFilter, total, hasCards } = browse

// The shopping list's params (issue #292) — exactly the export's: this grid's committed
// `q`, its set scope, the non-default sort and the copy-count filter, so "Buy all" is the
// rows on screen and can never disagree with the export beside it.
const buyListParams = computed(() => ({
  q: query.value || undefined,
  set: setCode.value,
  ...toSortParam(sort.value, defaultSort.value),
  includeRelated: includeRelated.value,
  ...copiesFilterParams(copiesFilter.value),
}))
</script>

<template>
  <div class="mx-auto max-w-page px-4 pt-6 pb-10">
    <PageBreadcrumbs
      :items="[
        { label: 'Wish list', to: '/wishlist' },
        { label: gameName, to: `/wishlist/${game}` },
        { label: heading },
      ]"
    />

    <!-- Signed out (session resolved): prompt to sign in rather than bouncing to the login
         page (matches the landing view, preserving ?redirect). While the initial session is
         still resolving, show the pending grid instead of flashing the prompt at a returning
         signed-in visitor. -->
    <CollectionSignInPrompt
      v-if="auth.sessionResolved && !auth.isAuthenticated"
      :game-name="gameName"
      list="wishlist"
    />

    <HoldingsBrowse
      v-else-if="auth.isAuthenticated"
      :browse="browse"
      :title="heading"
      list="wishlist"
      reveal-label="Show all cards to add some"
    >
      <!-- Flat views only: the grouped views serve different endpoints than the ones the
           exports reuse, so the button hides rather than hand back a file that isn't the rows
           on screen. List mode exports the wish-list listing (real wanted counts, foils
           tagged); ghost mode *is* the catalog listing, so it exports the public search. -->
      <template #actions>
        <CardExportMenu
          v-if="!grouped"
          compact
          :game="game"
          :set-code="setCode"
          :list="showGhosts ? undefined : 'wishlist'"
          :query="query"
          :sort="sort"
          :default-sort="defaultSort"
          :include-related="includeRelated"
          :copies="copiesFilter"
          :total="total"
          :disabled="!hasCards"
        />
        <!-- "Buy all" (issue #292) over the same rows the export drains. Gated like it, and
             never over the catalog listing, which isn't a shopping list. -->
        <BuyListDialog
          v-if="hasCards && !grouped && !showGhosts"
          :game="game"
          :params="buyListParams"
          cards-only
        />
      </template>
      <template #empty>
        <template v-if="scoped">You haven't wishlisted any cards from {{ heading }} yet.</template>
        <template v-else>Your {{ gameName }} wish list is empty.</template>
      </template>
    </HoldingsBrowse>

    <!-- Initial session still resolving: reserve the card grid's layout. -->
    <CardGridSkeleton v-else />
  </div>
</template>
