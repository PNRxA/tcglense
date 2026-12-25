<script setup lang="ts">
import PageBreadcrumbs from '@/components/PageBreadcrumbs.vue'
import HoldingsBrowse from '@/components/cards/HoldingsBrowse.vue'
import CardExportMenu from '@/components/cards/CardExportMenu.vue'
import CardGridSkeleton from '@/components/cards/CardGridSkeleton.vue'
import CollectionSignInPrompt from '@/components/collection/CollectionSignInPrompt.vue'
import {
  useCollectionDropsQuery,
  useCollectionQuery,
  useCollectionSubtypesQuery,
  useCollectionSummaryQuery,
  useOwnedCounts,
} from '@/composables/useCollection'
import { useHoldingsBrowse } from '@/composables/useHoldingsBrowse'
import { useAuthStore } from '@/stores/auth'

// Owned cards for a game, either the whole collection (`/collection/:game/cards`) or
// scoped to one set (`/collection/:game/sets/:code`). The two routes share this view;
// `code` is the only difference (undefined = all cards), mirroring the catalog's
// CardsBrowseView / SetView split against one collection.
//
// The reactive engine is `useHoldingsBrowse` and the page under the breadcrumbs is
// `HoldingsBrowse.vue`, both shared with WishlistBrowseView and the two public views; this file
// is only what makes it the collection.
const props = defineProps<{ game: string; code?: string }>()
const auth = useAuthStore()

const browse = useHoldingsBrowse(props, {
  basePath: '/collection',
  useListQuery: useCollectionQuery,
  useDropsQuery: useCollectionDropsQuery,
  useSubtypesQuery: useCollectionSubtypesQuery,
  useSummaryQuery: useCollectionSummaryQuery,
  useCounts: useOwnedCounts,
  enableWishlistHearts: true,
  enableLeavingFilter: true,
  copy: {
    title: ({ scoped, setName, gameName }) =>
      scoped ? `${setName} — your ${gameName} collection` : `All your ${gameName} cards`,
    ownSearchPlaceholder: 'Search your collection — name, c:r, t:goblin…',
    ownLoadingLabel: 'Loading your cards…',
    ownErrorMessage: "Couldn't load your collection. Please retry.",
  },
})
const { setCode, scoped, gameName, showGhosts, includeRelated, grouped, heading } = browse
const { query, sort, defaultSort, copiesFilter, leavingActive, total, hasCards } = browse
</script>

<template>
  <div class="mx-auto max-w-page px-4 pt-6 pb-10">
    <PageBreadcrumbs
      :items="[
        { label: 'Collection', to: '/collection' },
        { label: gameName, to: `/collection/${game}` },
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
    />

    <HoldingsBrowse
      v-else-if="auth.isAuthenticated"
      :browse="browse"
      :title="heading"
      show-bulk
      reveal-label="Show all cards to add some"
    >
      <!-- Flat views only: the grouped views serve different endpoints than the ones the
           exports reuse, so the button hides rather than hand back a file that isn't the rows
           on screen. Owned mode exports the collection listing (real counts, foils tagged);
           ghost mode *is* the catalog listing, so it exports the public catalog search. -->
      <template #actions>
        <CardExportMenu
          v-if="!grouped"
          compact
          :game="game"
          :set-code="setCode"
          :list="showGhosts ? undefined : 'collection'"
          :query="query"
          :sort="sort"
          :default-sort="defaultSort"
          :include-related="includeRelated"
          :copies="copiesFilter"
          :leaving-standard="leavingActive"
          :total="total"
          :disabled="!hasCards"
        />
      </template>
      <template #empty>
        <template v-if="scoped">You don't own any cards from {{ heading }} yet.</template>
        <template v-else>Your {{ gameName }} collection is empty.</template>
      </template>
    </HoldingsBrowse>

    <!-- Initial session still resolving: reserve the card grid's layout. -->
    <CardGridSkeleton v-else />
  </div>
</template>
