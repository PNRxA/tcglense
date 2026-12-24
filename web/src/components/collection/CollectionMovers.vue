<script setup lang="ts">
import { computed, ref, toRef } from 'vue'
import { Skeleton } from '@/components/ui/skeleton'
import ChangeWindowToggle from '@/components/shared/ChangeWindowToggle.vue'
import MoverLists from '@/components/shared/MoverLists.vue'
import MoverRankControls from '@/components/shared/MoverRankControls.vue'
import SetsScopeToggle from '@/components/collection/SetsScopeToggle.vue'
import CollapsibleSection from '@/components/shared/CollapsibleSection.vue'
import { useCollectionMoversQuery } from '@/composables/useCollection'
import { useCurrency } from '@/composables/useCurrency'
import type { MoverMinPrice, MoverWindow } from '@/lib/api'
import { DEFAULT_MOVER_MIN_PRICE, type MoverRank } from '@/lib/valueChange'

// The collection landing's "Biggest movers" panel (issues #360/#392/#435): the largest gain
// and loss movements across the cards and sealed products the user owns, from one day through
// all captured history.
//
// It **rests collapsed** behind the shared `CollapsibleSection` disclosure (like the
// breakdown and value-chart panels beside it, and the deck page's analytics): the landing is
// a set grid with three analytics panels above it, and open, the three push the grid a
// screen down. The body — window selector, Singles/Sealed switch and the two lists — mounts
// only while open, and the query is gated on the same state, so a collapsed panel costs
// nothing (per-mount state, deliberately not remembered: see `DeckStats`).
// The active window is fetched on demand — only the visible date range is computed server-side
// — so most visitors, who never leave the default, never pay for the other six windows or the
// all-time scan. Switching windows refetches once then caches (switching back is instant), and
// the Singles/Sealed switch stays a pure client-side toggle since both kinds ship in each
// window response. Week is the default: daily moves are often tiny or empty on a young
// collection, while longer windows hide the news.
// The lists rank by `$` change or by `%` change (the market trends' shared `MoverRankControls`):
// both rankings ride every response, so that switch is client-side too; the `%` lists' baseline
// floor (`$1+` … `$100+`) is the API's `min_price`, so changing it is one more keyed request.
const props = defineProps<{ game: string }>()
const gameId = toRef(() => props.game)

// Bindable, so the landing can give the open panel the full row; per-mount either way.
const expanded = defineModel<boolean>('expanded', { default: false })
const activeWindow = ref<MoverWindow>('week')
const showSealed = ref(false)
const rank = ref<MoverRank>('usd')
const minPrice = ref<MoverMinPrice>(DEFAULT_MOVER_MIN_PRICE)
const query = useCollectionMoversQuery(gameId, activeWindow, minPrice, { enabled: expanded })

const movers = computed(() => query.data.value)
const activeSeries = computed(() => (showSealed.value ? movers.value?.sealed : movers.value))
const activeList = computed(() => activeSeries.value?.[activeWindow.value])
const pct = computed(() => rank.value === 'pct')
const gainers = computed(
  () => (pct.value ? activeList.value?.pct_gainers : activeList.value?.gainers) ?? [],
)
const losers = computed(
  () => (pct.value ? activeList.value?.pct_losers : activeList.value?.losers) ?? [],
)
// A young collection can have day movement before week/month baselines exist, so
// emptiness is judged per-window (both sides empty → one centered message) — and per ranking:
// the `%` lists are the `$` movers that clear the floor, so a window with `$` movers can still
// have no `%` ones, which is the floor's doing, not the history's.
const windowEmpty = computed(() => !gainers.value.length && !losers.value.length)
const noHistory = computed(
  () => !activeList.value?.gainers.length && !activeList.value?.losers.length,
)

const money = useCurrency()
// The `%` lists' floor as the response applied it (`min_price_usd`), else as picked.
const floorText = computed(() => {
  const usd = movers.value?.min_price_usd ?? `${minPrice.value}.00`
  return money.formatUsd(usd) ?? usd
})

// The reference date the movements are measured to, e.g. "Jul 12" — shown subtly beside the
// controls so a stale snapshot is legible as such. The 1D list can fall back to the
// previous available snapshot day independently of the longer windows.
const asOfText = computed(() => {
  const asOf =
    activeWindow.value === 'day' ? activeSeries.value?.day_as_of : activeSeries.value?.as_of
  if (!asOf) return null
  const date = new Date(`${asOf}T00:00:00`)
  if (Number.isNaN(date.getTime())) return asOf
  return new Intl.DateTimeFormat(undefined, { month: 'short', day: 'numeric' }).format(date)
})
</script>

<template>
  <CollapsibleSection
    v-model:expanded="expanded"
    title="Biggest movers"
    blurb="The largest single-copy price moves, in dollars or percent, across the cards and sealed products you own."
    heading="h2"
  >
    <div class="mb-4 flex flex-wrap items-center justify-between gap-2">
      <span v-if="asOfText" class="text-muted-foreground text-xs">as of {{ asOfText }}</span>
      <div class="flex max-w-full flex-wrap items-center justify-end gap-2">
        <SetsScopeToggle v-model="showSealed" collected-label="Singles" second-label="Sealed" />
        <ChangeWindowToggle v-model="activeWindow" label="Biggest movers window" />
      </div>
      <div class="flex w-full flex-wrap items-center justify-between gap-2">
        <p class="text-muted-foreground min-w-0 text-xs">
          <template v-if="pct">
            The biggest percentage moves among items worth at least {{ floorText }} at the start of
            the window.
          </template>
        </p>
        <MoverRankControls
          v-model:rank="rank"
          v-model:min-price="minPrice"
          class="ml-auto justify-end"
        />
      </div>
    </div>
    <!-- Loading: placeholder rows shaped like the loaded grid (Skeleton is
         reduced-motion aware), so the panel doesn't jump when the data lands. -->
    <div
      v-if="query.isPending.value"
      class="grid gap-x-6 gap-y-4 xl:grid-cols-2"
      aria-hidden="true"
    >
      <div v-for="side in 2" :key="side" class="space-y-2">
        <Skeleton class="h-4 w-24" />
        <Skeleton v-for="row in 3" :key="row" class="h-14 w-full" />
      </div>
    </div>
    <p v-else-if="query.isError.value" class="text-muted-foreground py-12 text-sm">
      Couldn't load movers.
    </p>
    <p v-else-if="noHistory" class="text-muted-foreground py-10 text-center text-sm">
      Not enough price history yet for this window.
    </p>
    <p v-else-if="windowEmpty" class="text-muted-foreground py-10 text-center text-sm">
      No price moves above this minimum for this window.
    </p>
    <MoverLists v-else :game="game" :gainers="gainers" :losers="losers" />
  </CollapsibleSection>
</template>
