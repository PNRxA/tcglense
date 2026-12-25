<script setup lang="ts">
import { computed, toRef } from 'vue'
import { RouterLink } from 'vue-router'
import PageBreadcrumbs from '@/components/PageBreadcrumbs.vue'
import HoldingsBrowse from '@/components/cards/HoldingsBrowse.vue'
import { useHoldingsBrowse } from '@/composables/useHoldingsBrowse'
import {
  usePublicCollectionDropsQuery,
  usePublicCollectionQuery,
  usePublicCollectionSubtypesQuery,
  usePublicCollectionSummaryQuery,
  usePublicOwnedCounts,
} from '@/composables/usePublicCollection'

// The read-only card list of a user's public collection (issues #361/#362): either every
// owned card (`/u/:handle/:game/cards`) or scoped to one set (`/u/:handle/:game/sets/:code`).
// It drives the SAME shared engine as the authed `CollectionBrowseView` — the pattern the
// public *landing* already uses for `useHoldingsLanding` — by binding the handle into the
// token-less public query hooks via closures (`publicRead: true`). So the full authed control
// set comes for free: top + bottom pagers, show-ghosts, card-size + sort menus, the
// count/value/copies header line, the set-scoped by-drop grouping + scope bar, and the
// foil-vs-regular owned indicator — only the grids render READ-ONLY (a static owned badge, no
// quick-add editor). A 404 (private/unknown handle or game) renders the not-found state.
const props = defineProps<{ handle: string; game: string; code?: string }>()
const handle = toRef(props, 'handle')
const game = toRef(props, 'game')
// The owner's display handle is the username part of the URL handle (`alice-0001` → `alice`).
const username = computed(() => props.handle.replace(/-\d{1,4}$/, ''))

const browse = useHoldingsBrowse(props, {
  basePath: `/u/${props.handle}`,
  publicRead: true,
  useListQuery: (g, p, q, s, setCode, opts) =>
    usePublicCollectionQuery(handle, g, p, q, s, setCode, opts),
  useDropsQuery: (g, c, p, q, opts) => usePublicCollectionDropsQuery(handle, g, c, p, q, opts),
  useSubtypesQuery: (g, c, p, q, opts) =>
    usePublicCollectionSubtypesQuery(handle, g, c, p, q, opts),
  useSummaryQuery: (g, setCode, opts) => usePublicCollectionSummaryQuery(handle, g, setCode, opts),
  useCounts: (g, cards) => usePublicOwnedCounts(handle, g, cards),
  copy: {
    title: ({ scoped: isScoped, setName, gameName: name }) =>
      isScoped ? `${setName} — ${username.value}'s ${name}` : `${username.value}'s ${name} cards`,
    description: ({ gameName: name }) =>
      `${username.value}'s public ${name} collection on TCGLense.`,
    ownSearchPlaceholder: 'Search this collection — name, c:r, t:goblin…',
    ownLoadingLabel: 'Loading cards…',
    ownErrorMessage: "Couldn't load this collection. Please retry.",
  },
})

// `notFound` gates the whole view on the handle-scoped (all-cards) summary — it 404s for a
// private/unknown handle or game regardless of the set scope or show-ghosts mode (where the
// active list is the always-200 public catalog). Same key as the engine's own all-cards
// summary read, so this dedupes to a single request. Mirrors the landing view.
const summaryQuery = usePublicCollectionSummaryQuery(handle, game)
const notFound = computed(() => summaryQuery.isError.value)
const { game: gameRef, scoped, gameName, heading } = browse
</script>

<template>
  <div class="mx-auto max-w-page px-4 pt-6 pb-10">
    <div v-if="notFound" class="py-20 text-center">
      <h1 class="text-2xl font-semibold tracking-tight">Collection not found</h1>
      <p class="text-muted-foreground mt-2">This collection is private or doesn't exist.</p>
      <RouterLink to="/" class="text-primary mt-4 inline-block underline underline-offset-2">
        Go home
      </RouterLink>
    </div>

    <template v-else>
      <PageBreadcrumbs
        :items="[
          { label: `@${username}`, to: `/u/${handle}` },
          { label: gameName, to: `/u/${handle}/${gameRef}` },
          { label: heading },
        ]"
      />
      <HoldingsBrowse
        :browse="browse"
        :title="scoped ? heading : `${username}'s ${gameName} cards`"
        readonly
        show-bulk
      >
        <template #empty>
          <template v-if="scoped">{{ username }} owns no cards from {{ heading }}.</template>
          <template v-else>{{ username }}'s {{ gameName }} collection is empty.</template>
        </template>
      </HoldingsBrowse>
    </template>
  </div>
</template>
