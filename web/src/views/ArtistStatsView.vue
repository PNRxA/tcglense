<script setup lang="ts">
import { toRef } from 'vue'
import { RouterLink } from 'vue-router'
import { Tags } from '@lucide/vue'
import { buttonVariants } from '@/components/ui/button'
import PageBreadcrumbs from '@/components/PageBreadcrumbs.vue'
import ArtistLeaderboard from '@/components/stats/ArtistLeaderboard.vue'
import ArtistStatsSkeleton from '@/components/stats/ArtistStatsSkeleton.vue'
import ArtistStatsSummary from '@/components/stats/ArtistStatsSummary.vue'
import ArtTagList from '@/components/stats/ArtTagList.vue'
import { useArtistStats } from '@/composables/useArtistStats'
import { useGameName } from '@/composables/useCatalog'
import { artTagsBrowsePath, artistStatsPath } from '@/lib/artistStats'
import { usePageMeta } from '@/lib/seo'

// The artists & art-tags page: who illustrated the game's cards (a leaderboard by printings
// or by distinct artworks, with active years, each artist's most-printed artwork and their
// signature art tags) and what the art depicts (the most common subjects and the broad
// categories, from Scryfall Tagger art tags). Public and the same for every visitor; the
// ordering lives in the URL (`useArtistStats`). Without the art-tag data the tag sections say
// so rather than showing zeros.
const props = defineProps<{ game: string }>()
const game = toRef(props, 'game')
const gameName = useGameName(game)
const { sort, query, data, rows, hiddenRows, expanded } = useArtistStats(game)

usePageMeta({
  title: () => `${gameName.value} artists & art`,
  description: () =>
    `Who illustrated ${gameName.value} cards — the most prolific artists by printings and ` +
    `distinct artworks, their active years and most-printed art — and what the art depicts.`,
  canonicalPath: () => artistStatsPath(game.value),
})
</script>

<template>
  <div class="mx-auto max-w-6xl px-4 py-10">
    <PageBreadcrumbs :items="[{ label: 'Stats' }, { label: gameName }, { label: 'Artists' }]" />

    <header class="mb-6">
      <h1 class="text-3xl font-semibold tracking-tight">{{ gameName }} artists &amp; art</h1>
      <p class="text-muted-foreground mt-2 text-sm">
        Who illustrated the catalog's printings, and what the art depicts.
      </p>
    </header>

    <ArtistStatsSkeleton v-if="query.isPending.value" />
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
          <!-- By path, not route name: the tag-browse page ships with the stats hub. -->
          <RouterLink
            :to="artTagsBrowsePath(game)"
            :class="buttonVariants({ variant: 'outline', size: 'sm' })"
            class="shrink-0"
          >
            <Tags aria-hidden="true" />
            View all art tags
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
      <div
        v-else
        class="bg-card flex flex-col items-center rounded-xl border px-6 py-12 text-center"
      >
        <Tags class="text-muted-foreground size-8" aria-hidden="true" />
        <p class="mt-3 font-medium">Art tags aren't loaded yet.</p>
        <p class="text-muted-foreground mt-1 max-w-md text-sm">
          What the art depicts comes from Scryfall Tagger's art tags, which this catalog hasn't
          imported yet — so there are no subject counts or signature tags to show, rather than
          zeros.
        </p>
      </div>
    </div>
  </div>
</template>
