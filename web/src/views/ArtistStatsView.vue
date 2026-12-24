<script setup lang="ts">
import { computed, toRef } from 'vue'
import { RouterLink } from 'vue-router'
import { ArrowRight, Tags } from '@lucide/vue'
import ArtistLeaderboard from '@/components/stats/ArtistLeaderboard.vue'
import ArtistStatsSkeleton from '@/components/stats/ArtistStatsSkeleton.vue'
import ArtistStatsSummary from '@/components/stats/ArtistStatsSummary.vue'
import ArtTagList from '@/components/stats/ArtTagList.vue'
import StatsEmptyState from '@/components/stats/StatsEmptyState.vue'
import StatsSubpageHeader from '@/components/stats/StatsSubpageHeader.vue'
import StatsUnknownGame from '@/components/stats/StatsUnknownGame.vue'
import { useArtistStats } from '@/composables/useArtistStats'
import { useStatsSubpage } from '@/composables/useStatsSubpage'
import { isNotFound } from '@/lib/pageMeta'
import { tagBrowsePagePath } from '@/lib/tagBrowse'

// The artists & art-tags page: who illustrated the game's cards (a leaderboard by printings
// or by distinct artworks, with active years, each artist's most-printed artwork and their
// signature art tags) and what the art depicts (the most common subjects and the broad
// categories, from Scryfall Tagger art tags). Public and the same for every visitor; the
// ordering lives in the URL (`useArtistStats`). Without the art-tag data the tag sections say
// so rather than showing zeros. Heading, breadcrumbs and head tags are the stats pages' shared
// ones, worded by its `artists` entry in `lib/statsPages.ts`.
const props = defineProps<{ game: string }>()
const game = toRef(props, 'game')
const { sort, query, data, rows, hiddenRows, expanded } = useArtistStats(game)
const notFound = computed(() => isNotFound(query.error.value))
const { page, gameName, unknownGame } = useStatsSubpage(game, 'artists', notFound)
</script>

<template>
  <div class="mx-auto max-w-page px-4 pt-6 pb-10">
    <StatsSubpageHeader :game="game" :game-name="gameName" :page="page" />

    <StatsUnknownGame v-if="unknownGame" :game="game" />
    <ArtistStatsSkeleton v-else-if="query.isPending.value" />
    <p v-else-if="query.isError.value || !data" class="text-destructive py-12">
      Couldn't load the artist statistics. Please retry.
    </p>
    <div
      v-else
      class="space-y-6 transition-opacity"
      :class="query.isPlaceholderData.value ? 'opacity-60' : ''"
      :aria-busy="query.isPlaceholderData.value"
    >
      <ArtistStatsSummary :stats="data" />
      <ArtistLeaderboard
        v-model:sort="sort"
        v-model:expanded="expanded"
        :game="game"
        :rows="rows"
        :hidden-rows="hiddenRows"
        :total-artists="data.artists.total_artists"
        :min-artworks="data.signature_min_artworks"
        :tags-loaded="data.art_tags != null"
      />
      <section v-if="data.art_tags" class="space-y-3" aria-labelledby="art-tags-heading">
        <div class="flex flex-wrap items-end justify-between gap-x-4 gap-y-2">
          <div class="min-w-0">
            <h2 id="art-tags-heading" class="text-lg font-semibold">What the art depicts</h2>
            <p class="text-muted-foreground mt-0.5 text-xs">From Scryfall Tagger's art tags.</p>
          </div>
          <RouterLink
            :to="tagBrowsePagePath(game, 'art')"
            class="text-primary inline-flex shrink-0 items-center gap-1 text-sm font-medium hover:underline"
            data-test="view-all-art-tags"
          >
            View all art tags
            <ArrowRight class="size-4" aria-hidden="true" />
          </RouterLink>
        </div>
        <div class="grid gap-6 lg:grid-cols-2">
          <ArtTagList
            :game="game"
            title="Most depicted subjects"
            description="The most-used art tags with the broad categories set aside, by share of tagged artworks. A subject's count includes its own more specific tags."
            :tags="data.art_tags.common"
          />
          <ArtTagList
            :game="game"
            title="Broad categories"
            description="Tags that other common tags nest inside — an artwork tagged “squirrel” is also tagged “rodent” and “animal” — so they top any raw count."
            :tags="data.art_tags.broad"
            show-nested
          />
        </div>
      </section>
      <StatsEmptyState
        v-else
        :icon="Tags"
        title="Art tags haven't been imported on this server yet."
        compact
        data-test="art-tags-unavailable"
      >
        What the art depicts comes from Scryfall Tagger's art tags. Until they're imported there are
        no subject counts or signature tags to show — rather than zeros.
      </StatsEmptyState>
    </div>
  </div>
</template>
