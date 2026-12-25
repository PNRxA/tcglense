<script setup lang="ts">
import { computed, ref, toRef, watch } from 'vue'
import { LayoutGrid } from '@lucide/vue'
import { RouterLink, useRoute, useRouter } from 'vue-router'
import PageBreadcrumbs from '@/components/PageBreadcrumbs.vue'
import PageHeader from '@/components/PageHeader.vue'
import CardSearchBox from '@/components/cards/CardSearchBox.vue'
import StaleNotice from '@/components/cards/StaleNotice.vue'
import StickySearchBar from '@/components/cards/StickySearchBar.vue'
import CollectionSignInPrompt from '@/components/collection/CollectionSignInPrompt.vue'
import HoldingSetTile from '@/components/holdings/HoldingSetTile.vue'
import { buttonVariants } from '@/components/ui/button'
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select'
import { Skeleton } from '@/components/ui/skeleton'
import { patchQuery } from '@/composables/useCardSearch'
import { useGameName } from '@/composables/useCatalog'
import { useCollectionSetsQuery } from '@/composables/useCollection'
import { useCurrency } from '@/composables/useCurrency'
import { ownedSetRow } from '@/lib/holdingOverview'
import { usePageMeta } from '@/lib/seo'
import {
  DEFAULT_SET_PROGRESS_SORT,
  isSetComplete,
  listSetProgress,
  parseSetProgressSort,
  SET_PROGRESS_SORTS,
  setPercentLabel,
  setProgressPath,
  setProgressSummary,
} from '@/lib/setProgress'
import { SET_TILE_GRID_CLASS } from '@/lib/setTileGrid'
import { useAuthStore } from '@/stores/auth'

// Every set the reader owns cards in and how complete it is: the collection landing's "Set
// progress" strip in full, over the same cached read. The order lives in the URL (`?sort=`).
const props = defineProps<{ game: string }>()
const game = toRef(props, 'game')

const auth = useAuthStore()
const gameName = useGameName(game)
const money = useCurrency()
const route = useRoute()
const router = useRouter()

const setsQuery = useCollectionSetsQuery(game)
const heldSets = computed(() => setsQuery.data.value?.data)

const sort = computed({
  get: () => parseSetProgressSort(route.query.sort),
  set: (value) =>
    patchQuery(route, router, { sort: value === DEFAULT_SET_PROGRESS_SORT ? undefined : value }),
})
const filter = ref('')
watch(game, () => {
  filter.value = ''
})
const query = computed(() => filter.value.trim())

const tiles = computed(() =>
  listSetProgress(heldSets.value ?? [], sort.value, query.value).map((set) => ({
    row: ownedSetRow(set, money.formatUsd),
    share: setPercentLabel(set),
    complete: isSetComplete(set),
  })),
)
const summary = computed(() => setProgressSummary(heldSets.value ?? []))

// Per-account page — kept out of search indexes.
usePageMeta({
  title: () => `Your ${gameName.value} set progress`,
  canonicalPath: () => setProgressPath(game.value),
  noindex: true,
})
</script>

<template>
  <div class="mx-auto max-w-page px-4 pt-6 pb-10">
    <PageBreadcrumbs
      :items="[
        { label: 'Collection', to: '/collection' },
        { label: gameName, to: `/collection/${game}` },
        { label: 'Set progress' },
      ]"
    />

    <CollectionSignInPrompt
      v-if="auth.sessionResolved && !auth.isAuthenticated"
      :game-name="gameName"
    />

    <template v-else>
      <PageHeader title="Set progress">
        <!-- The line's place is held while the sets load. -->
        <template v-if="setsQuery.isPending.value || heldSets?.length" #default>{{
          heldSets ? summary : '\u00a0'
        }}</template>
      </PageHeader>

      <div v-if="setsQuery.isPending.value" role="status">
        <span class="sr-only">Loading your sets…</span>
        <div :class="SET_TILE_GRID_CLASS" aria-hidden="true">
          <Skeleton v-for="tile in 12" :key="tile" class="h-17 rounded-xl" />
        </div>
      </div>
      <p v-else-if="!heldSets" class="text-destructive py-12">Couldn't load sets. Please retry.</p>
      <template v-else>
        <StaleNotice v-if="setsQuery.isError.value" />
        <div v-if="!heldSets.length" class="py-12 text-center">
          <p class="text-muted-foreground">No sets with collected cards yet.</p>
          <RouterLink
            :to="{ path: `/collection/${game}`, query: { sets: 'all' } }"
            :class="buttonVariants({ variant: 'default' })"
            class="mt-4"
          >
            <LayoutGrid />
            Show all sets to start adding
          </RouterLink>
        </div>
        <template v-else>
          <StickySearchBar class="mb-5 flex items-center gap-2 sm:gap-3">
            <CardSearchBox
              v-model="filter"
              class="min-w-0 flex-1 sm:max-w-sm [&_input]:h-11 md:[&_input]:h-9"
              aria-label="Filter sets by name or code"
              placeholder="Filter sets…"
            />
            <Select v-model="sort">
              <SelectTrigger
                class="w-47 shrink-0 data-[size=default]:h-11 max-[359px]:w-32 *:data-[slot=select-value]:block *:data-[slot=select-value]:truncate sm:ml-auto sm:w-52 md:data-[size=default]:h-9"
                aria-label="Sort sets by"
              >
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                <SelectItem v-for="s in SET_PROGRESS_SORTS" :key="s.value" :value="s.value">
                  {{ s.label }}
                </SelectItem>
              </SelectContent>
            </Select>
          </StickySearchBar>

          <p v-if="!tiles.length" class="text-muted-foreground py-12">
            No sets match “{{ query }}”.
          </p>
          <ul v-else :class="SET_TILE_GRID_CLASS">
            <li v-for="tile in tiles" :key="tile.row.code" class="min-w-0">
              <HoldingSetTile
                :set="tile.row"
                :to="`/collection/${game}/sets/${tile.row.code}`"
                :share="tile.share"
                :complete="tile.complete"
              />
            </li>
          </ul>
        </template>
      </template>
    </template>
  </div>
</template>
