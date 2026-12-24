<script setup lang="ts">
import { computed, toRef } from 'vue'
import AlmanacChartCard from '@/components/stats/AlmanacChartCard.vue'
import StatsEmptyState from '@/components/stats/StatsEmptyState.vue'
import StatsMethodNote from '@/components/stats/StatsMethodNote.vue'
import StatsSkeleton from '@/components/stats/StatsSkeleton.vue'
import StatsSubpageHeader from '@/components/stats/StatsSubpageHeader.vue'
import StatsUnknownGame from '@/components/stats/StatsUnknownGame.vue'
import { useAlmanacTimeline } from '@/composables/useAlmanac'
import { useStatsSubpage } from '@/composables/useStatsSubpage'
import { yearSpan } from '@/lib/almanac'
import { timelineCharts } from '@/lib/almanacTimeline'
import { isNotFound } from '@/lib/pageMeta'

// A game's catalog over time: printings, new cards and sets per year, and how the new cards'
// mana value, colours, creature size, rules text and keywords have moved. Public catalog data,
// the same for every visitor; every chart comes from `timelineCharts`, so this only lays out.
const props = defineProps<{ game: string }>()
const game = toRef(props, 'game')
const query = useAlmanacTimeline(game)
const notFound = computed(() => isNotFound(query.error.value))
const { page, gameName, unknownGame } = useStatsSubpage(game, 'timeline', notFound)

const timeline = computed(() => query.data.value)
const charts = computed(() => (timeline.value ? timelineCharts(timeline.value) : []))
const span = computed(() => yearSpan(timeline.value?.years ?? []))
</script>

<template>
  <div class="mx-auto max-w-page px-4 pt-6 pb-10">
    <StatsSubpageHeader :game="game" :game-name="gameName" :page="page" />

    <StatsUnknownGame v-if="unknownGame" :game="game" />
    <StatsSkeleton v-else-if="query.isPending.value" />
    <p v-else-if="query.isError.value || !timeline" class="text-destructive py-12">
      Couldn't load the timeline. Please retry.
    </p>
    <div v-else class="space-y-6">
      <StatsEmptyState
        v-if="!timeline.years.length"
        :icon="page.icon"
        title="No dated cards in the catalog yet."
        data-test="timeline-empty"
      >
        The timeline counts cards by the year they were first printed; it fills in once the catalog
        has cards with a release date.
      </StatsEmptyState>
      <template v-else>
        <p v-if="timeline.partial_year != null" class="text-muted-foreground text-sm">
          {{ timeline.partial_year }} is still under way: its figures run to
          {{ timeline.method.as_of }} and are drawn faded.
        </p>
        <!-- An odd last chart takes the whole row in two columns. -->
        <div class="grid gap-4 lg:grid-cols-2 2xl:grid-cols-3">
          <AlmanacChartCard
            v-for="chart in charts"
            :key="chart.key"
            class="lg:last:odd:col-span-2 2xl:last:odd:col-span-1"
            :data-chart="chart.key"
            :title="chart.title"
            :caption="chart.caption"
            :span="span"
            :series="chart.series"
            :kind="chart.kind"
            :format="chart.format"
            :note="chart.note"
            :toggleable="chart.toggleable"
            :partial-year="timeline.partial_year"
          />
        </div>
      </template>
      <StatsMethodNote :method="timeline.method" />
    </div>
  </div>
</template>
