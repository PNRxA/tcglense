<script setup lang="ts">
import { computed, ref, toRef } from 'vue'
import { Tags } from '@lucide/vue'
import { RouterLink } from 'vue-router'
import SegmentedToggle from '@/components/shared/SegmentedToggle.vue'
import ColorPieGrid from '@/components/stats/ColorPieGrid.vue'
import StatsMethodNote from '@/components/stats/StatsMethodNote.vue'
import StatsSkeleton from '@/components/stats/StatsSkeleton.vue'
import StatsSubpageHeader from '@/components/stats/StatsSubpageHeader.vue'
import StatsUnknownGame from '@/components/stats/StatsUnknownGame.vue'
import { useAlmanacColorPie } from '@/composables/useAlmanac'
import { useStatsSubpage } from '@/composables/useStatsSubpage'
import { humanise } from '@/lib/almanac'
import { PIE_READINGS, type PieReading } from '@/lib/almanacColorPie'
import { isNotFound } from '@/lib/pageMeta'
import { statsPagePath } from '@/lib/statsPages'

// What each colour actually does, by function tag: a heatmap read two ways — who gets an
// effect, and how much of each colour does it. With no function tags imported the page says so
// rather than drawing a grid of zeros. Public catalog data, the same for every visitor.
const props = defineProps<{ game: string }>()
const game = toRef(props, 'game')
const query = useAlmanacColorPie(game)
const notFound = computed(() => isNotFound(query.error.value))
const { page, gameName, unknownGame } = useStatsSubpage(game, 'color-pie', notFound)

const pie = computed(() => query.data.value)
const reading = ref<PieReading>('tag')
const readingNote = computed(() =>
  reading.value === 'tag'
    ? 'Each row: of the cards with that function, the share in each colour.'
    : 'Each column: of that colour’s non-land cards, the share with each function.',
)
const functionTagsPath = computed(() => statsPagePath(game.value, 'function-tags'))
const missing = computed(() => (pie.value?.missing_tags ?? []).map(humanise).join(', '))
</script>

<template>
  <div class="mx-auto max-w-6xl px-4 py-10">
    <StatsSubpageHeader :game="game" :game-name="gameName" :page="page">
      <template v-if="pie?.available" #actions>
        <SegmentedToggle v-model="reading" :options="PIE_READINGS" label="Colour pie reading" />
      </template>
    </StatsSubpageHeader>

    <StatsUnknownGame v-if="unknownGame" :game="game" />
    <StatsSkeleton v-else-if="query.isPending.value" :cards="1" />
    <p v-else-if="query.isError.value || !pie" class="text-destructive py-12">
      Couldn't load the colour pie. Please retry.
    </p>
    <div v-else class="space-y-6">
      <div
        v-if="!pie.available"
        class="bg-card flex flex-col items-center rounded-xl border px-6 py-16 text-center"
        data-test="pie-unavailable"
      >
        <Tags class="text-muted-foreground size-8" aria-hidden="true" />
        <p class="mt-3 font-medium">Function tags haven't been imported on this server yet.</p>
        <p class="text-muted-foreground mt-1 max-w-md text-sm">
          The colour pie is built from Scryfall's function tags (removal, card draw, ramp …). Until
          they're imported there's nothing to chart — which isn't the same as no card doing
          anything.
        </p>
      </div>
      <section v-else class="bg-card min-w-0 rounded-xl border p-4 shadow-sm">
        <p class="text-muted-foreground mb-3 text-sm">
          {{ readingNote }} A stronger tint is a larger share.
        </p>
        <ColorPieGrid :game="game" :pie="pie" :reading="reading" />
        <p class="text-muted-foreground mt-3 text-xs">
          Colours are a card's own (not its colour identity); multicolour is two or more. Each
          function links to a search for its cards, which lists every printing.
        </p>
        <p class="text-muted-foreground mt-1 text-xs">
          These are a curated handful of tags. For every function tag in the Tagger vocabulary, see
          <RouterLink :to="functionTagsPath" class="text-foreground underline">
            function tags</RouterLink
          >.
        </p>
        <p v-if="missing" class="text-muted-foreground mt-1 text-xs" data-test="missing-tags">
          Not in this server's tag data: {{ missing }}.
        </p>
      </section>
      <StatsMethodNote :method="pie.method" />
    </div>
  </div>
</template>
