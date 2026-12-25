<script setup lang="ts">
import { computed, onBeforeUnmount, ref, useId, watch } from 'vue'
import { ChartPie, ChevronDown, Layers, TrendingUp } from '@lucide/vue'
import { useRoute, useRouter } from 'vue-router'
import CollectionMovers from '@/components/collection/CollectionMovers.vue'
import HoldingBreakdownPanel from '@/components/holdings/HoldingBreakdownPanel.vue'
import HoldingBuildable from '@/components/holdings/HoldingBuildable.vue'
import { Skeleton } from '@/components/ui/skeleton'
import type { HoldingsLandingState } from '@/composables/useHoldingsLanding'
import { insightLabels, type HoldingInsight } from '@/lib/holdingInsights'

// The landings' analytics, in one card: a row of buttons, each opening its section underneath, at
// most one at a time. The row looks the same whatever is open, so nothing the reader is aiming at
// moves: a section only pushes down what comes after the card. A surface with a single section (the
// wish list) gets a plain titled disclosure instead of a lone button in a row.
//
// Pressing the open section's button closes it, so these are disclosure buttons (`aria-expanded`)
// and not ARIA tabs, which always have one selected and move with the arrow keys.
//
// Each section is a rate-limited analytics read, held back until it is opened. Which one is open
// lives in the landing engine, remembered per device.
const props = defineProps<{
  landing: HoldingsLandingState
  /** Offer the owner's biggest price moves. */
  movers?: boolean
  /** Whether `movers` is still a guess: the row waits, and the movers stay closed and unread. */
  moversPending?: boolean
  /** Offer the precons ranked by how much of each the owner holds. */
  buildable?: boolean
}>()

const {
  game,
  countNoun,
  hasBreakdown,
  breakdown,
  breakdownPending,
  breakdownError,
  hasStats,
  overviewPending: pending,
  openInsight,
} = props.landing

const ICONS = { value: ChartPie, movers: TrendingUp, build: Layers }
const BLURBS: Record<HoldingInsight, string> = {
  value:
    countNoun === 'wanted'
      ? 'Cost and copies by rarity, colour, type and finish, and your most expensive wanted cards.'
      : 'Value and copies by rarity, colour, type and finish, and your most valuable holdings.',
  movers: 'The largest single-copy price moves across the cards and sealed products you own.',
  build: 'The preconstructed decks you own the most of.',
}

const id = useId()
// The breakdown and the ranking read cards, so somebody holding only sealed products has neither.
const cards = computed(() => pending.value || hasStats.value)
const sections = computed(() =>
  (
    [
      ['value', hasBreakdown && cards.value],
      ['movers', props.movers],
      ['build', props.buildable && cards.value],
    ] as [HoldingInsight, boolean][]
  )
    .filter(([, shown]) => shown)
    .map(([key]) => ({
      key,
      ...insightLabels(key, countNoun),
      icon: ICONS[key],
      blurb: BLURBS[key],
      buttonId: `${id}-${key}`,
      panelId: `${id}-${key}-panel`,
    })),
)
const single = computed(() => sections.value.length === 1)
// Until it is known which sections there are, the row is a placeholder.
const rowPending = computed(() => pending.value || !!props.moversPending)
// A remembered section this surface doesn't offer (movers hidden in the settings) is closed.
const active = computed(() => {
  if (openInsight.value === 'movers' && props.moversPending) return null
  return sections.value.find((section) => section.key === openInsight.value)?.key ?? null
})
function toggle(key: HoldingInsight) {
  openInsight.value = active.value === key ? '' : key
}

// `?insight=movers` (Home's "More movers") lands with that section open. Read once, then dropped,
// so a reload keeps whatever the reader chose since.
const route = useRoute()
const router = useRouter()
const card = ref<HTMLElement>()
const arriving = ref(false)
watch(
  () => route.query.insight,
  (wanted) => {
    if (wanted === undefined) return
    const section = sections.value.find(({ key }) => key === wanted)
    if (!section) return
    openInsight.value = section.key
    arriving.value = true
    const query = { ...route.query }
    delete query.insight
    void router.replace({ query, hash: route.hash })
  },
  { immediate: true },
)
// Once the value card above has its height, bring the section into view. With the summaries cached
// that is on mount, while the router is still about to scroll the new page to its top: it does so
// in microtasks after the navigation, so a timer always comes after it.
let scrollTimer: ReturnType<typeof setTimeout> | undefined
watch(
  () => arriving.value && !pending.value,
  (ready) => {
    if (!ready) return
    arriving.value = false
    scrollTimer = setTimeout(() => card.value?.scrollIntoView?.({ block: 'start' }))
  },
  { immediate: true, flush: 'post' },
)
onBeforeUnmount(() => clearTimeout(scrollTimer))
</script>

<template>
  <section
    v-if="sections.length"
    ref="card"
    class="bg-card scroll-mt-4 rounded-xl border shadow-sm"
    :aria-label="countNoun === 'wanted' ? 'Wish list insights' : 'Collection insights'"
  >
    <!-- Shaped like the row, so nothing below moves when the summaries land. -->
    <div v-if="rowPending" class="flex h-11 items-center px-4" aria-hidden="true">
      <Skeleton class="h-4 w-full max-w-md" />
    </div>
    <!-- No class here or on the buttons' boxes may depend on what is open: that is what keeps the
         row still. -->
    <div v-else data-testid="insight-row" class="flex md:px-1">
      <h2
        v-for="section in sections"
        :key="section.key"
        class="min-w-0 flex-1"
        :class="single ? '' : 'md:flex-none'"
      >
        <button
          :id="section.buttonId"
          type="button"
          class="focus-visible:ring-ring/50 relative flex h-11 w-full items-center gap-2 rounded-xl text-sm font-medium transition-colors outline-none after:absolute after:inset-x-2 after:bottom-0 after:h-0.5 after:rounded-full focus-visible:ring-3 focus-visible:ring-inset"
          :class="[
            single ? 'justify-between px-4 md:px-3' : 'justify-center px-2 md:px-3',
            active === section.key
              ? ['text-foreground', single ? '' : 'after:bg-primary']
              : 'text-muted-foreground hover:text-foreground',
          ]"
          :aria-label="section.title"
          :aria-expanded="active === section.key"
          :aria-controls="section.panelId"
          @click="toggle(section.key)"
        >
          <span class="flex min-w-0 items-center gap-2">
            <component :is="section.icon" class="size-4 shrink-0" aria-hidden="true" />
            <span v-if="single">{{ section.title }}</span>
            <template v-else>
              <span class="capitalize sm:hidden">{{ section.short }}</span>
              <span class="whitespace-nowrap max-sm:hidden">{{ section.title }}</span>
            </template>
          </span>
          <ChevronDown
            class="size-4 shrink-0 transition-transform"
            :class="active === section.key ? 'rotate-180' : ''"
            aria-hidden="true"
          />
        </button>
      </h2>
    </div>

    <!-- The sections stay mounted and draw only while open, so a facet, a window or a ranking
         picked in one survives a look at another. -->
    <div
      v-for="section in sections"
      :id="section.panelId"
      :key="section.key"
      role="region"
      :aria-label="section.title"
      :hidden="active !== section.key"
      class="border-t px-4 py-4"
    >
      <p v-if="active === section.key" class="text-muted-foreground mb-3 text-sm">
        {{ section.blurb }}
      </p>
      <HoldingBreakdownPanel
        v-if="section.key === 'value'"
        :open="active === 'value'"
        :game="game"
        :breakdown="breakdown"
        :pending="breakdownPending"
        :error="breakdownError"
        :count-noun="countNoun"
      />
      <CollectionMovers
        v-else-if="section.key === 'movers'"
        :open="active === 'movers'"
        :waiting="pending"
        :game="game"
      />
      <HoldingBuildable v-else :open="active === 'build'" :waiting="pending" :game="game" />
    </div>
  </section>
</template>
