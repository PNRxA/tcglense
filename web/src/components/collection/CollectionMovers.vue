<script setup lang="ts">
import { computed, ref, toRef } from 'vue'
import { Skeleton } from '@/components/ui/skeleton'
import ChangeWindowToggle from '@/components/shared/ChangeWindowToggle.vue'
import MoverLists from '@/components/shared/MoverLists.vue'
import SetsScopeToggle from '@/components/collection/SetsScopeToggle.vue'
import CollapsibleSection from '@/components/shared/CollapsibleSection.vue'
import { useCollectionMoversQuery } from '@/composables/useCollection'
import type { MoverWindow } from '@/lib/api'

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
const props = defineProps<{ game: string }>()
const gameId = toRef(() => props.game)

const expanded = ref(false)
const activeWindow = ref<MoverWindow>('week')
const showSealed = ref(false)
const query = useCollectionMoversQuery(gameId, activeWindow, { enabled: expanded })

const movers = computed(() => query.data.value)
const activeSeries = computed(() => (showSealed.value ? movers.value?.sealed : movers.value))
const activeList = computed(() => activeSeries.value?.[activeWindow.value])
const gainers = computed(() => activeList.value?.gainers ?? [])
const losers = computed(() => activeList.value?.losers ?? [])
// A young collection can have day movement before week/month baselines exist, so
// emptiness is judged per-window (both sides empty → one centered message).
const windowEmpty = computed(() => !gainers.value.length && !losers.value.length)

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
    blurb="The largest single-copy price gains and losses across the cards and sealed products you own."
    heading="h2"
    class="mt-6"
  >
    <div class="mb-4 flex flex-wrap items-center justify-between gap-2">
      <span v-if="asOfText" class="text-muted-foreground text-xs">as of {{ asOfText }}</span>
      <div class="flex max-w-full flex-wrap items-center justify-end gap-2">
        <SetsScopeToggle v-model="showSealed" collected-label="Singles" second-label="Sealed" />
        <ChangeWindowToggle v-model="activeWindow" label="Biggest movers window" />
      </div>
    </div>
    <!-- Loading: placeholder rows shaped like the loaded grid (Skeleton is
         reduced-motion aware), so the panel doesn't jump when the data lands. -->
    <div
      v-if="query.isPending.value"
      class="grid gap-x-6 gap-y-4 sm:grid-cols-2"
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
    <p v-else-if="windowEmpty" class="text-muted-foreground py-10 text-center text-sm">
      Not enough price history yet for this window.
    </p>
    <MoverLists v-else :game="game" :gainers="gainers" :losers="losers" />
  </CollapsibleSection>
</template>
