<script setup lang="ts">
import { computed, toRef } from 'vue'
import { RouterLink } from 'vue-router'
import PageBreadcrumbs from '@/components/PageBreadcrumbs.vue'
import HoldingsHeader from '@/components/holdings/HoldingsHeader.vue'
import HoldingsLanding from '@/components/holdings/HoldingsLanding.vue'
import { useGameName } from '@/composables/useCatalog'
import { useHoldingsLanding } from '@/composables/useHoldingsLanding'
import {
  usePublicWishlistProductSummaryQuery,
  usePublicWishlistSetsQuery,
  usePublicWishlistSummaryQuery,
} from '@/composables/usePublicWishlist'
import { usePageMeta } from '@/lib/seo'

// A user's public wish-list landing for a game (issue #493): the sets they want cards in
// (grouped + filterable, with per-set wanted counts/values) plus a "View all cards" link and
// the wanted sealed products. Read-only and indexable — it drives the *same* `useHoldingsLanding`
// engine as the authed wish-list landing, fed public (token-less) summary/sets queries. A 404
// (private/unknown handle or game) renders the not-found state. The wish-list twin of
// PublicCollectionView; a wish list is a shopping list, so no bulk slice.
const props = defineProps<{ handle: string; game: string }>()
const handle = toRef(props, 'handle')
const gameName = useGameName(toRef(props, 'game'))
// The owner's display handle is the username part of the URL handle (`alice-0001` → `alice`).
const username = computed(() => props.handle.replace(/-\d{1,4}$/, ''))

const landing = useHoldingsLanding(props, {
  useSummaryQuery: (g) => usePublicWishlistSummaryQuery(handle, g),
  useProductSummaryQuery: (g) => usePublicWishlistProductSummaryQuery(handle, g),
  useHeldSetsQuery: (g) => usePublicWishlistSetsQuery(handle, g),
  list: 'wishlist',
  handle,
  basePath: () => `/u/${props.handle}/wishlist`,
  countNoun: 'wanted',
  withBulk: false,
})

const { game: gameId } = landing

// The landing's `activeError` flips with the inherited `?sets=all` scope toggle (it then reads
// the always-200 public catalog list), so gate not-found on the handle-scoped summary query
// instead — it 404s for a private/unknown handle regardless of the toggle. Same key as the
// engine's own summary read, so this dedupes to a single request.
const summaryQuery = usePublicWishlistSummaryQuery(handle, gameId)
const notFound = computed(() => summaryQuery.isError.value)

usePageMeta({
  title: () => `${username.value}'s ${gameName.value} wish list`,
  description: () => `${username.value}'s public ${gameName.value} wish list on TCGLense.`,
  canonicalPath: () => `/u/${handle.value}/wishlist/${gameId.value}`,
})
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
        :items="[{ label: `@${username}`, to: `/u/${handle}` }, { label: `${gameName} wish list` }]"
      />

      <HoldingsHeader :title="`${username}'s ${gameName} wish list`" />
      <HoldingsLanding :landing="landing" />
    </template>
  </div>
</template>
