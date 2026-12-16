<script setup lang="ts">
import { computed, toRef } from 'vue'
import { RouterLink } from 'vue-router'
import { Layers } from '@lucide/vue'
import PageBreadcrumbs from '@/components/PageBreadcrumbs.vue'
import PreconIdentitySpread from '@/components/precons/stats/PreconIdentitySpread.vue'
import PreconStaples from '@/components/precons/stats/PreconStaples.vue'
import PreconStatsSkeleton from '@/components/precons/stats/PreconStatsSkeleton.vue'
import PreconStatsSummary from '@/components/precons/stats/PreconStatsSummary.vue'
import PreconValuableCards from '@/components/precons/stats/PreconValuableCards.vue'
import PreconValueVsMsrp from '@/components/precons/stats/PreconValueVsMsrp.vue'
import PreconYearChart from '@/components/precons/stats/PreconYearChart.vue'
import { useGameName, useUnknownGame } from '@/composables/useCatalog'
import { usePreconCatalogStatsQuery } from '@/composables/usePrecons'
import { ApiError } from '@/lib/api'
import { pageMetaOptions, preconStatsPageMeta } from '@/lib/pageMeta'
import { preconsPath } from '@/lib/precons'
import { usePageMeta } from '@/lib/seo'

// The precon catalog stats page (`GET /api/games/{game}/stats/precons`): the cards Wizards
// keeps putting in precons, decks per year and type, the colour-identity spread, estimated
// value against MSRP and the priciest printings shipped. Public and the same for every visitor;
// one read, no view state. The sections are presentational (`components/precons/stats/`), the
// shaping is `lib/preconStats`. The head wording is `lib/pageMeta`'s, mirrored by the API's
// server-rendered head; an unknown game is a soft 404 there and a not-found notice here.
const props = defineProps<{ game: string }>()
const game = toRef(props, 'game')
const gameName = useGameName(game)
const unknownGame = useUnknownGame(game)

usePageMeta(
  pageMetaOptions(() => preconStatsPageMeta(game.value, gameName.value, unknownGame.value)),
)

const query = usePreconCatalogStatsQuery(game)
const stats = computed(() => query.data.value ?? null)
const notFound = computed(
  () =>
    unknownGame.value ||
    (query.error.value instanceof ApiError && query.error.value.status === 404),
)
</script>

<template>
  <div class="mx-auto max-w-6xl px-4 py-10">
    <PageBreadcrumbs
      :items="[
        { label: 'Decks', to: '/decks' },
        { label: gameName, to: `/decks/${game}` },
        { label: 'Preconstructed', to: preconsPath(game) },
        { label: 'Stats' },
      ]"
    />

    <header class="mb-6">
      <h1 class="text-3xl font-semibold tracking-tight">
        Preconstructed deck stats — {{ gameName }}
      </h1>
      <p v-if="!notFound" class="text-muted-foreground mt-2 text-sm">
        Across every {{ gameName }} preconstructed deck: the cards in the most precons, releases by
        year and type, colour-identity coverage, and estimated value against MSRP.
      </p>
    </header>

    <div v-if="notFound" class="bg-card rounded-xl border px-6 py-16 text-center">
      <p class="font-medium">There's no game “{{ game }}” here.</p>
      <RouterLink to="/precons" class="text-primary mt-2 inline-block text-sm hover:underline">
        Browse preconstructed decks by game
      </RouterLink>
    </div>
    <PreconStatsSkeleton v-else-if="query.isPending.value" />
    <p v-else-if="query.isError.value || !stats" class="text-destructive py-12">
      Couldn't load preconstructed deck stats. Please retry.
    </p>
    <div
      v-else-if="stats.deck_count === 0"
      class="bg-card flex flex-col items-center rounded-xl border px-6 py-16 text-center"
    >
      <Layers class="text-muted-foreground size-8" aria-hidden="true" />
      <p class="mt-3 font-medium">No preconstructed decks for {{ gameName }} yet.</p>
      <p class="text-muted-foreground mt-1 max-w-md text-sm">
        Decklists arrive with the sealed-product sync; the stats fill in once there are some.
      </p>
    </div>
    <div v-else class="space-y-6">
      <PreconStatsSummary :stats="stats" />
      <PreconStaples
        :game="game"
        :staples="stats.staples"
        :basis="stats.staple_basis"
        :min-decks="stats.staple_min_decks"
      />
      <PreconYearChart :by-year="stats.by_year" :by-type="stats.by_type" />
      <PreconValueVsMsrp :game="game" :value="stats.value" :deck-count="stats.deck_count" />
      <PreconIdentitySpread
        :rows="stats.by_color_identity"
        :unknown="stats.color_identity_unknown"
      />
      <PreconValuableCards :game="game" :cards="stats.valuable_cards" />
    </div>
  </div>
</template>
