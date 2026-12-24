<script setup lang="ts">
import { computed, toRef } from 'vue'
import { Skeleton } from '@/components/ui/skeleton'
import CollapsibleSection from '@/components/shared/CollapsibleSection.vue'
import SetCostBlock from '@/components/sets/SetCostBlock.vue'
import SetManaCurve from '@/components/sets/SetManaCurve.vue'
import SetRankList from '@/components/sets/SetRankList.vue'
import SetReprintShare from '@/components/sets/SetReprintShare.vue'
import SetStatBars from '@/components/sets/SetStatBars.vue'
import { useSetStats } from '@/composables/useSetStats'
import { artistQuery, countOf, keywordQuery, statBars } from '@/lib/setStats'

// The set page's stats panel: what the set is made of and what it costs, from the public
// `GET …/sets/{code}/stats` read. It rests collapsed behind the shared disclosure and fetches
// only once opened (per-mount state, like the holdings breakdown). Every section hides when the
// set has nothing to say in it — no curve for a set nothing in it is cast from, no cost for an
// unpriced set, no reprint split when nothing is flagged. Catalog data only: the visitor's own
// owned counts stay on the grid below.
const props = defineProps<{ game: string; code: string }>()

// The page can own the open state, to open the panel from a button elsewhere.
const expanded = defineModel<boolean>('expanded', { default: false })
const { query, stats, sections, empty } = useSetStats(
  toRef(props, 'game'),
  toRef(props, 'code'),
  expanded,
)

const setPath = computed(() => `/cards/${props.game}/sets/${props.code}`)
const colorBars = computed(() =>
  stats.value ? statBars('color', stats.value.colors, stats.value.cards) : [],
)
const rarityBars = computed(() =>
  stats.value ? statBars('rarity', stats.value.rarities, stats.value.printings) : [],
)
const typeBars = computed(() =>
  stats.value ? statBars('card_type', stats.value.card_types, stats.value.cards) : [],
)
const keywords = computed(() =>
  (stats.value?.keywords ?? []).map((k) => ({
    name: k.key,
    count: k.count,
    to: { path: setPath.value, query: { q: keywordQuery(k.key) } },
  })),
)
const artists = computed(() =>
  (stats.value?.artists ?? []).map((a) => ({
    name: a.name,
    count: a.printings,
    to: { path: setPath.value, query: { q: artistQuery(a.name) } },
  })),
)
// The footnotes only where they explain something on screen: a land bucket, or type counts
// that sum past the card total.
const colorNote = computed(() =>
  stats.value?.colors.some((c) => c.key === 'land')
    ? 'Lands are counted apart, whatever their colour identity.'
    : undefined,
)
const typeNote = computed(() => {
  const s = stats.value
  if (!s) return undefined
  const sum = s.card_types.reduce((acc, t) => acc + t.count, 0)
  return sum > s.cards ? 'A card with two types counts in each.' : undefined
})
const headline = computed(() => {
  const s = stats.value
  if (!s) return ''
  const distinct = `${s.cards.toLocaleString()} distinct ${s.cards === 1 ? 'card' : 'cards'}`
  return `${countOf(s.printings, 'printing')} · ${distinct}`
})
</script>

<template>
  <CollapsibleSection
    v-model:expanded="expanded"
    title="Set stats"
    blurb="Colours, rarities, curve, keywords, artists and what one of everything costs."
    heading="h2"
  >
    <div
      v-if="query.isPending.value"
      class="grid gap-6 sm:grid-cols-2 lg:grid-cols-3"
      aria-hidden="true"
    >
      <div v-for="block in 3" :key="block" class="space-y-3">
        <Skeleton class="h-4 w-24" />
        <Skeleton v-for="row in 4" :key="row" class="h-5 w-full" />
      </div>
    </div>
    <p v-else-if="query.isError.value" class="text-muted-foreground py-8 text-sm">
      Couldn't load the set's stats.
    </p>
    <p v-else-if="empty" class="text-muted-foreground py-8 text-center text-sm">
      No cards in this set yet.
    </p>
    <template v-else-if="stats && sections">
      <p class="text-muted-foreground mb-5 text-xs">
        {{ headline }}. Colour, curve, type, keyword and new-card figures count distinct cards;
        rarity, artist and cost figures count printings.
      </p>
      <div class="grid gap-x-8 gap-y-8 sm:grid-cols-2 lg:grid-cols-3">
        <SetStatBars
          v-if="sections.colors"
          title="Colour identity"
          :bars="colorBars"
          noun="card"
          :note="colorNote"
        />
        <SetStatBars v-if="sections.rarities" title="Rarity" :bars="rarityBars" noun="printing" />
        <SetManaCurve
          v-if="sections.curve"
          :buckets="stats.mana_curve"
          :curve-cards="stats.curve_cards"
          :average-mana-value="stats.average_mana_value"
        />
        <SetStatBars
          v-if="sections.types"
          title="Card types"
          :bars="typeBars"
          noun="card"
          :note="typeNote"
        />
        <SetReprintShare v-if="sections.reprints && stats.reprints" :reprints="stats.reprints" />
        <SetRankList
          v-if="sections.keywords"
          title="Top keywords"
          :items="keywords"
          noun="card"
          :total="stats.keyword_count"
          total-noun="keywords"
        />
        <SetRankList
          v-if="sections.artists"
          title="Top artists"
          :items="artists"
          noun="printing"
          :total="stats.artist_count"
          total-noun="artists"
        />
        <SetCostBlock v-if="sections.cost && stats.cost" :game="game" :cost="stats.cost" />
      </div>
    </template>
  </CollapsibleSection>
</template>
