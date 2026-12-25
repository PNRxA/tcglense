<script setup lang="ts">
import { computed, toRef } from 'vue'
import { RouterLink } from 'vue-router'
import PageBreadcrumbs from '@/components/PageBreadcrumbs.vue'
import HoldingsBrowse from '@/components/cards/HoldingsBrowse.vue'
import { useHoldingsBrowse } from '@/composables/useHoldingsBrowse'
import {
  usePublicWishlistDropsQuery,
  usePublicWishlistOwnedCounts,
  usePublicWishlistQuery,
  usePublicWishlistSubtypesQuery,
  usePublicWishlistSummaryQuery,
} from '@/composables/usePublicWishlist'

// The read-only card list of a user's public wish list (issue #493): either every wanted card
// (`/u/:handle/wishlist/:game/cards`) or scoped to one set (`.../wishlist/:game/sets/:code`).
// It drives the SAME shared engine as the authed `WishlistBrowseView` by binding the handle into
// the token-less public query hooks via closures (`publicRead: true`). The full authed control
// set comes for free — only the grids render READ-ONLY (a static wanted badge, no editor). A 404
// (private/unknown handle or game) renders the not-found state. The wish-list twin of
// PublicCollectionBrowseView.
const props = defineProps<{ handle: string; game: string; code?: string }>()
const handle = toRef(props, 'handle')
const game = toRef(props, 'game')
// The owner's display handle is the username part of the URL handle (`alice-0001` → `alice`).
const username = computed(() => props.handle.replace(/-\d{1,4}$/, ''))

const browse = useHoldingsBrowse(props, {
  basePath: `/u/${props.handle}/wishlist`,
  publicRead: true,
  useListQuery: (g, p, q, s, setCode, opts) =>
    usePublicWishlistQuery(handle, g, p, q, s, setCode, opts),
  useDropsQuery: (g, c, p, q, opts) => usePublicWishlistDropsQuery(handle, g, c, p, q, opts),
  useSubtypesQuery: (g, c, p, q, opts) => usePublicWishlistSubtypesQuery(handle, g, c, p, q, opts),
  useSummaryQuery: (g, setCode, opts) => usePublicWishlistSummaryQuery(handle, g, setCode, opts),
  useCounts: (g, cards) => usePublicWishlistOwnedCounts(handle, g, cards),
  copy: {
    title: ({ scoped: isScoped, setName, gameName: name }) =>
      isScoped
        ? `${setName} — ${username.value}'s ${name} wish list`
        : `${username.value}'s ${name} wish list`,
    description: ({ gameName: name }) =>
      `${username.value}'s public ${name} wish list on TCGLense.`,
    ownSearchPlaceholder: 'Search this wish list — name, c:r, t:goblin…',
    ownLoadingLabel: 'Loading cards…',
    ownErrorMessage: "Couldn't load this wish list. Please retry.",
  },
})

// `notFound` gates the whole view on the handle-scoped (all-cards) summary — it 404s for a
// private/unknown handle or game regardless of scope. Same key as the engine's own all-cards
// summary read, so this dedupes to a single request.
const summaryQuery = usePublicWishlistSummaryQuery(handle, game)
const notFound = computed(() => summaryQuery.isError.value)
const { game: gameRef, scoped, gameName, heading } = browse
</script>

<template>
  <div class="mx-auto max-w-page px-4 pt-6 pb-10">
    <div v-if="notFound" class="py-20 text-center">
      <h1 class="text-2xl font-semibold tracking-tight">Wish list not found</h1>
      <p class="text-muted-foreground mt-2">This wish list is private or doesn't exist.</p>
      <RouterLink to="/" class="text-primary mt-4 inline-block underline underline-offset-2">
        Go home
      </RouterLink>
    </div>

    <template v-else>
      <PageBreadcrumbs
        :items="[
          { label: `@${username}`, to: `/u/${handle}` },
          { label: `${gameName} wish list`, to: `/u/${handle}/wishlist/${gameRef}` },
          { label: heading },
        ]"
      />
      <HoldingsBrowse
        :browse="browse"
        :title="scoped ? heading : `${username}'s ${gameName} wish list`"
        readonly
      >
        <template #empty>
          <template v-if="scoped">{{ username }} wants no cards from {{ heading }}.</template>
          <template v-else>{{ username }}'s {{ gameName }} wish list is empty.</template>
        </template>
      </HoldingsBrowse>
    </template>
  </div>
</template>
