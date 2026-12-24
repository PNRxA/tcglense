<script setup lang="ts">
import PageBreadcrumbs from '@/components/PageBreadcrumbs.vue'
import CollectionSignInPrompt from '@/components/collection/CollectionSignInPrompt.vue'
import HoldingQuickAdd from '@/components/holdings/HoldingQuickAdd.vue'
import HoldingScanLink from '@/components/holdings/HoldingScanLink.vue'
import HoldingsHeader from '@/components/holdings/HoldingsHeader.vue'
import HoldingsLanding from '@/components/holdings/HoldingsLanding.vue'
import BuyListDialog from '@/components/wishlist/BuyListDialog.vue'
import WishlistSettingsMenu from '@/components/wishlist/WishlistSettingsMenu.vue'
import { useGameName } from '@/composables/useCatalog'
import { useHoldingsLanding } from '@/composables/useHoldingsLanding'
import {
  useWishlistBreakdownQuery,
  useWishlistProductSummaryQuery,
  useWishlistSetsQuery,
  useWishlistSummaryQuery,
} from '@/composables/useWishlist'
import { usePageMeta } from '@/lib/seo'
import { useAuthStore } from '@/stores/auth'

// The per-game wish-list landing (issue #167): the collection landing's twin, the same shared
// HoldingsLanding fed the wish list's queries. A wish list is a shopping list, so it has "Buy all"
// in place of import/export, and no bulk slice, value movement or history. The card grids live on
// WishlistBrowseView (`/wishlist/:game/cards` + `.../sets/:code`).
const props = defineProps<{ game: string }>()

const landing = useHoldingsLanding(props, {
  useSummaryQuery: useWishlistSummaryQuery,
  useProductSummaryQuery: useWishlistProductSummaryQuery,
  useHeldSetsQuery: useWishlistSetsQuery,
  useBreakdownQuery: useWishlistBreakdownQuery,
  list: 'wishlist',
  basePath: '/wishlist',
  countNoun: 'wanted',
  withBulk: false,
})
const { game: gameId, hasAnyHoldings } = landing

const gameName = useGameName(gameId)
const auth = useAuthStore()

// Per-account page — kept out of search indexes.
usePageMeta({
  title: () => `Your ${gameName.value} wish list`,
  canonicalPath: () => `/wishlist/${gameId.value}`,
  noindex: true,
})
</script>

<template>
  <div class="mx-auto max-w-page px-4 pt-6 pb-10">
    <PageBreadcrumbs :items="[{ label: 'Wish list', to: '/wishlist' }, { label: gameName }]" />

    <!-- Signed out (session resolved): prompt right here rather than bouncing to the login page.
         While the initial session is still resolving, the landing's own loading state stands in,
         so a signed-in returning visitor never flashes the sign-in prompt. -->
    <CollectionSignInPrompt
      v-if="auth.sessionResolved && !auth.isAuthenticated"
      :game-name="gameName"
      list="wishlist"
    />

    <template v-else>
      <HoldingsHeader :title="`Your ${gameName} wish list`">
        <template #actions>
          <template v-if="auth.isAuthenticated">
            <HoldingQuickAdd :game="game" list="wishlist" class="flex-1 xl:w-72 xl:flex-none" />
            <HoldingScanLink list="wishlist" />
            <!-- "Buy all" (issue #292): the whole list, cards and sealed products, to a store's
                 bulk-entry page. Disabled until there's something of either kind on it. -->
            <BuyListDialog :game="game" :disabled="!hasAnyHoldings" compact />
            <WishlistSettingsMenu :game="game" />
          </template>
        </template>
      </HoldingsHeader>

      <HoldingsLanding :landing="landing" />
    </template>
  </div>
</template>
