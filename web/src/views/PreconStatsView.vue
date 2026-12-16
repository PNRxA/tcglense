<script setup lang="ts">
import { computed, toRef } from 'vue'
import { RouterLink } from 'vue-router'
import { ArrowRight } from '@lucide/vue'
import PreconIdentitySpread from '@/components/precons/stats/PreconIdentitySpread.vue'
import PreconStaples from '@/components/precons/stats/PreconStaples.vue'
import PreconStatsSkeleton from '@/components/precons/stats/PreconStatsSkeleton.vue'
import PreconStatsSummary from '@/components/precons/stats/PreconStatsSummary.vue'
import PreconValuableCards from '@/components/precons/stats/PreconValuableCards.vue'
import PreconValueVsMsrp from '@/components/precons/stats/PreconValueVsMsrp.vue'
import PreconYearChart from '@/components/precons/stats/PreconYearChart.vue'
import StatsSubpageHeader from '@/components/stats/StatsSubpageHeader.vue'
import StatsUnknownGame from '@/components/stats/StatsUnknownGame.vue'
import { useGameName, useUnknownGame } from '@/composables/useCatalog'
import { usePreconCatalogStatsQuery } from '@/composables/usePrecons'
import { isNotFound, pageMetaOptions, preconStatsPageMeta } from '@/lib/pageMeta'
import { preconsPath } from '@/lib/precons'
import { usePageMeta } from '@/lib/seo'
import { statsPage } from '@/lib/statsPages'

// The stats hub's `precons` page (`GET /api/games/{game}/stats/precons`): the cards Wizards
// keeps putting in precons, decks per year and type, the colour-identity spread, estimated
// value against MSRP and the priciest printings shipped. Public and the same for every visitor;
// one read, no view state. It opens like its sibling stats pages (`StatsSubpageHeader`: the
// trail back to the game's stats landing, the registry tile's own title and description) but
// keeps its own head: `lib/pageMeta`'s wording, which the API mirrors in the server-rendered
// head (the siblings are shell-only server-side). The sections are presentational
// (`components/precons/stats/`), the shaping is `lib/preconStats`. An unknown game is a soft 404
// there and the stats pages' shared not-found notice here.
const props = defineProps<{ game: string }>()
const game = toRef(props, 'game')
const page = statsPage('precons')
const gameName = useGameName(game)
const unknownInRegistry = useUnknownGame(game)

const query = usePreconCatalogStatsQuery(game)
const stats = computed(() => query.data.value ?? null)
const notFound = computed(() => unknownInRegistry.value || isNotFound(query.error.value))

usePageMeta(pageMetaOptions(() => preconStatsPageMeta(game.value, gameName.value, notFound.value)))
</script>

<template>
  <div class="mx-auto max-w-6xl px-4 py-10">
    <StatsSubpageHeader :game="game" :game-name="gameName" :page="page">
      <template v-if="!notFound" #actions>
        <RouterLink
          :to="preconsPath(game)"
          class="text-primary inline-flex items-center gap-1 text-sm font-medium hover:underline"
          data-test="browse-precons"
        >
          Browse preconstructed decks
          <ArrowRight class="size-4" aria-hidden="true" />
        </RouterLink>
      </template>
    </StatsSubpageHeader>

    <StatsUnknownGame v-if="notFound" :game="game" />
    <PreconStatsSkeleton v-else-if="query.isPending.value" />
    <p v-else-if="query.isError.value || !stats" class="text-destructive py-12">
      Couldn't load preconstructed deck stats. Please retry.
    </p>
    <div
      v-else-if="stats.deck_count === 0"
      class="bg-card flex flex-col items-center rounded-xl border px-6 py-16 text-center"
    >
      <component :is="page.icon" class="text-muted-foreground size-8" aria-hidden="true" />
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
