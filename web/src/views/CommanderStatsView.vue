<script setup lang="ts">
import { computed, nextTick, ref, toRef, watch } from 'vue'
import { X } from '@lucide/vue'
import PageBreadcrumbs from '@/components/PageBreadcrumbs.vue'
import ComboLandscape from '@/components/commanderStats/ComboLandscape.vue'
import CommanderGrowthChart from '@/components/commanderStats/CommanderGrowthChart.vue'
import CommanderIdentityTable from '@/components/commanderStats/CommanderIdentityTable.vue'
import CommanderPopularList from '@/components/commanderStats/CommanderPopularList.vue'
import CommanderStatsSkeleton from '@/components/commanderStats/CommanderStatsSkeleton.vue'
import CommanderStatsSummary from '@/components/commanderStats/CommanderStatsSummary.vue'
import GameChangerList from '@/components/commanderStats/GameChangerList.vue'
import IdentityPips from '@/components/commanderStats/IdentityPips.vue'
import { Button } from '@/components/ui/button'
import { useGameName, useUnknownGame } from '@/composables/useCatalog'
import { useCommanderLandscape } from '@/composables/useCommanderStats'
import { identityName, undatedNote } from '@/lib/commanderStats'
import { commanderStatsPageMeta, isNotFound, pageMetaOptions } from '@/lib/pageMeta'
import { usePageMeta } from '@/lib/seo'

// The commander landscape: who can lead a Commander deck in each of the 32 colour identities
// and how that grew by year, the most popular commanders, the combo database's shape and the
// Game Changers list — one public read (`useCommanderLandscape`), the same for every visitor.
// Picking an identity in the table points the growth chart and the popular list at it.
const props = defineProps<{ game: string }>()
const game = toRef(props, 'game')
const gameName = useGameName(game)
const unknownGame = useUnknownGame(game)
const {
  query,
  data,
  commanders,
  identities,
  years,
  selectedKey,
  selected,
  growth,
  maxCount,
  topPerIdentity,
} = useCommanderLandscape(game)

const notFound = computed(() => unknownGame.value || isNotFound(query.error.value))
/** Legal commanders the chart can't place (no printing date): the pick's, else every one. */
const undated = computed(() =>
  selected.value ? selected.value.undated : (commanders.value?.undated ?? 0),
)
const growthLabel = computed(() =>
  selected.value ? identityName(selected.value.identity) : 'Every identity',
)

// Below the two-column layout the chart sits under all 32 identity rows, so a pick would
// change nothing the reader can see: bring the chart to them (smoothly unless they asked for
// reduced motion). Wide layouts keep the chart beside the table and never scroll.
const growthCard = ref<HTMLElement | null>(null)
watch(selectedKey, async (key) => {
  if (key == null || typeof window === 'undefined' || !window.matchMedia) return
  if (!window.matchMedia('(max-width: 1023px)').matches) return
  await nextTick()
  const reduced = window.matchMedia('(prefers-reduced-motion: reduce)').matches
  growthCard.value?.scrollIntoView?.({ behavior: reduced ? 'auto' : 'smooth', block: 'start' })
})

usePageMeta(
  pageMetaOptions(() => commanderStatsPageMeta(game.value, gameName.value, notFound.value)),
)
</script>

<template>
  <div class="mx-auto max-w-6xl px-4 py-10">
    <PageBreadcrumbs
      :items="[{ label: gameName, to: `/cards/${game}` }, { label: 'Commander landscape' }]"
    />

    <header class="mb-6">
      <h1 class="text-3xl font-semibold tracking-tight">{{ gameName }} commander landscape</h1>
      <p class="text-muted-foreground mt-2 max-w-3xl text-sm">
        Every card that can lead a Commander deck, by colour identity and by the year it was first
        printed — with the most popular commanders, the combo database and the Game Changers list.
      </p>
    </header>

    <CommanderStatsSkeleton v-if="query.isPending.value" />
    <p v-else-if="notFound" class="text-muted-foreground py-12">
      There's no game called “{{ game }}”.
    </p>
    <p v-else-if="query.isError.value || !data || !commanders" class="text-destructive py-12">
      Couldn't load the commander landscape. Please retry.
    </p>
    <div v-else class="space-y-6">
      <CommanderStatsSummary :commanders="commanders" />

      <div class="grid gap-6 lg:grid-cols-[minmax(0,3fr)_minmax(0,2fr)]">
        <section class="bg-card rounded-xl border p-4 shadow-sm">
          <h2 class="text-base font-semibold">Commanders by colour identity</h2>
          <p class="text-muted-foreground mt-0.5 mb-4 text-xs">
            Pick an identity to see its growth and its most popular commanders.
          </p>
          <CommanderIdentityTable
            v-model:selected="selectedKey"
            :identities="identities"
            :max-count="maxCount"
          />
        </section>

        <div class="space-y-6">
          <section
            ref="growthCard"
            data-testid="growth-card"
            class="bg-card rounded-xl border p-4 shadow-sm"
          >
            <div class="flex items-start justify-between gap-3">
              <div class="min-w-0">
                <h2 class="text-base font-semibold">New commanders per year</h2>
                <p class="mt-0.5 flex items-center gap-1.5 text-xs">
                  <IdentityPips v-if="selected" :identity="selected.identity" />
                  <span class="text-muted-foreground">{{ growthLabel }}</span>
                </p>
              </div>
              <Button
                v-if="selected"
                variant="ghost"
                size="sm"
                class="-mt-1 -mr-2"
                @click="selectedKey = null"
              >
                <X class="size-4" aria-hidden="true" />
                Show all
              </Button>
            </div>
            <CommanderGrowthChart
              v-if="years.length"
              class="mt-3"
              :years="years"
              :counts="growth"
            />
            <p v-else class="text-muted-foreground mt-3 text-sm">No dated commanders to chart.</p>
            <p v-if="undated > 0" class="text-muted-foreground mt-2 text-xs" data-testid="undated">
              {{ undatedNote(undated) }}
            </p>
          </section>

          <CommanderPopularList
            :game="game"
            :ranked-available="commanders.ranked_available"
            :selected="selected"
            :top-per-identity="topPerIdentity"
          />
        </div>
      </div>

      <ComboLandscape :game="game" :combos="data.combos" />
      <GameChangerList :game="game" :list="data.game_changers" />
    </div>
  </div>
</template>
