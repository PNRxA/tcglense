<script setup lang="ts">
import { computed, toRef } from 'vue'
import { ArrowRight, Tags } from '@lucide/vue'
import { RouterLink } from 'vue-router'
import FunctionTagBars from '@/components/stats/FunctionTagBars.vue'
import HeatGrid from '@/components/stats/HeatGrid.vue'
import StatsMethodNote from '@/components/stats/StatsMethodNote.vue'
import StatsSkeleton from '@/components/stats/StatsSkeleton.vue'
import StatsSubpageHeader from '@/components/stats/StatsSubpageHeader.vue'
import StatsUnknownGame from '@/components/stats/StatsUnknownGame.vue'
import TagTrendChart from '@/components/stats/TagTrendChart.vue'
import { useAlmanacFunctionTags } from '@/composables/useAlmanac'
import { useStatsSubpage } from '@/composables/useStatsSubpage'
import { functionTagHeadline, tagBucketGrid } from '@/lib/almanacFunctionTags'
import { isNotFound } from '@/lib/pageMeta'
import { statsPagePath } from '@/lib/statsPages'
import { tagBrowsePagePath } from '@/lib/tagBrowse'
import { tagSearchLocation } from '@/lib/universalSearch'

// The whole function-tag vocabulary over the catalog's counted cards: the most common tags,
// the top twelve's share of each year's new cards, and their share of each rarity's and card
// type's cards. Unlike the colour pie (a curated handful, lands out) this is every Tagger
// function tag, lands in. No tags imported = an honest empty state. Public catalog data.
const props = defineProps<{ game: string }>()
const game = toRef(props, 'game')
const query = useAlmanacFunctionTags(game)
const notFound = computed(() => isNotFound(query.error.value))
const { page, gameName, unknownGame } = useStatsSubpage(game, 'function-tags', notFound)

const tags = computed(() => query.data.value)
const link = (slug: string) => tagSearchLocation(game.value, 'oracle', slug)
const rarity = computed(() => (tags.value ? tagBucketGrid(tags.value, 'rarity', link) : null))
const types = computed(() => (tags.value ? tagBucketGrid(tags.value, 'type', link) : null))
const browsePath = computed(() => tagBrowsePagePath(game.value, 'function'))
const colorPiePath = computed(() => statsPagePath(game.value, 'color-pie'))
</script>

<template>
  <div class="mx-auto max-w-6xl px-4 py-10">
    <StatsSubpageHeader :game="game" :game-name="gameName" :page="page">
      <template #actions>
        <RouterLink
          :to="browsePath"
          class="text-primary inline-flex items-center gap-1 text-sm font-medium hover:underline"
          data-test="view-all-tags"
        >
          View all function tags
          <ArrowRight class="size-4" aria-hidden="true" />
        </RouterLink>
      </template>
    </StatsSubpageHeader>

    <StatsUnknownGame v-if="unknownGame" :game="game" />
    <StatsSkeleton v-else-if="query.isPending.value" :cards="4" />
    <p v-else-if="query.isError.value || !tags" class="text-destructive py-12">
      Couldn't load the function tags. Please retry.
    </p>
    <div v-else class="space-y-6">
      <div
        v-if="!tags.available"
        class="bg-card flex flex-col items-center rounded-xl border px-6 py-16 text-center"
        data-test="tags-unavailable"
      >
        <Tags class="text-muted-foreground size-8" aria-hidden="true" />
        <p class="mt-3 font-medium">Function tags haven't been imported on this server yet.</p>
        <p class="text-muted-foreground mt-1 max-w-md text-sm">
          These figures are built from Scryfall's function tags. Until they're imported there's
          nothing to count — which isn't the same as no card doing anything.
        </p>
      </div>
      <template v-else>
        <div class="text-muted-foreground space-y-1 text-sm">
          <p class="text-foreground text-lg font-semibold" data-test="tags-headline">
            {{ functionTagHeadline(tags) }}
          </p>
          <p>
            Every function tag in the community-maintained Scryfall Tagger vocabulary, counted over
            the catalog's cards (lands included). For a curated handful read colour by colour, see
            <RouterLink :to="colorPiePath" class="text-foreground underline">
              the colour pie in practice</RouterLink
            >.
          </p>
        </div>

        <section class="bg-card min-w-0 rounded-xl border p-4 shadow-sm">
          <h2 class="text-base font-semibold">Most common function tags</h2>
          <p class="text-muted-foreground mt-0.5 mb-3 text-sm">
            Share of every counted card carrying the tag (a parent tag counts its children's cards).
          </p>
          <FunctionTagBars :game="game" :tags="tags.top" />
        </section>
        <TagTrendChart v-if="tags.trends.length" :tags="tags" />

        <section v-if="rarity && types && tags.trends.length" class="space-y-6">
          <div class="bg-card min-w-0 rounded-xl border p-4 shadow-sm" data-grid="rarity">
            <h2 class="text-base font-semibold">By rarity</h2>
            <p class="text-muted-foreground mt-0.5 mb-3 text-sm">
              Share of each rarity's cards carrying the tag, by the rarity of a card's first
              printing.
            </p>
            <HeatGrid
              heading="Function"
              :columns="rarity.columns"
              :rows="rarity.rows"
              :footer="rarity.footer"
            />
          </div>
          <div class="bg-card min-w-0 rounded-xl border p-4 shadow-sm" data-grid="type">
            <h2 class="text-base font-semibold">By card type</h2>
            <p class="text-muted-foreground mt-0.5 mb-3 text-sm">
              Share of each card type's cards carrying the tag, by the front face — an artifact
              creature counts under both.
            </p>
            <HeatGrid
              heading="Function"
              :columns="types.columns"
              :rows="types.rows"
              :footer="types.footer"
            />
          </div>
        </section>
        <p class="text-muted-foreground text-xs">
          These counts are the cards counted here, one per distinct card, so a tag can show fewer
          cards than in the tag browser, which counts every stored card.
        </p>
      </template>
      <StatsMethodNote :method="tags.method" />
    </div>
  </div>
</template>
