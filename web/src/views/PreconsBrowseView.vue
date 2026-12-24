<script setup lang="ts">
import { computed, ref, toRef } from 'vue'
import { RouterLink, useRoute, useRouter, type LocationQueryRaw } from 'vue-router'
import { Layers, LayoutGrid } from '@lucide/vue'
import { buttonVariants } from '@/components/ui/button'
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select'
import CardPagination from '@/components/cards/CardPagination.vue'
import CardSearchBox from '@/components/cards/CardSearchBox.vue'
import RadioSelectMenu from '@/components/cards/RadioSelectMenu.vue'
import StickySearchBar from '@/components/cards/StickySearchBar.vue'
import UpdatingCue from '@/components/cards/UpdatingCue.vue'
import UpdatingOverlay from '@/components/cards/UpdatingOverlay.vue'
import LoadingRow from '@/components/cards/LoadingRow.vue'
import PageBreadcrumbs from '@/components/PageBreadcrumbs.vue'
import DropSection from '@/components/cards/DropSection.vue'
import PreconBuildableLine from '@/components/decks/PreconBuildableLine.vue'
import PreconTile from '@/components/decks/PreconTile.vue'
import { useBuildablePreconsQuery } from '@/composables/useBuildablePrecons'
import { useCardSearch } from '@/composables/useCardSearch'
import { useGameName } from '@/composables/useCatalog'
import { useClampPage } from '@/composables/useClampPage'
import {
  PRECON_GROUP_PAGE_SIZE,
  PRECON_PAGE_SIZE,
  usePreconFacetsQuery,
  usePreconGroupsQuery,
  usePreconsQuery,
} from '@/composables/usePrecons'
import type { BuildableSort, PreconGrouping } from '@/lib/api'
import { BUILDABLE_RULES_NOTE, BUILDABLE_SORTS, isBuildableSort } from '@/lib/buildablePrecons'
import { usePageMeta } from '@/lib/seo'
import { useAuthStore } from '@/stores/auth'

// The precon *browse*, serving two routes the way `SealedBrowseView` serves its two:
//
//   /decks/:game/precons/all                  — every precon, grouped by set
//   /decks/:game/precons/sets/:code           — one set's precons, the landing's click-through
//   /decks/:game/precons/sets/:code?related=1 — that set *and its related sub-sets*, the
//                                               landing's grouped "All N decks" link
//
// `code` (undefined = the all-decks view) is the only per-route difference: it pins the set
// filter and hides the set `<Select>`. It makes three shapes rather than two, because a spanned
// group holds several sets and so behaves like the all-decks view wherever "how many sets are
// on screen" matters — see `singleSet` and the grouping options below. Public, like the rest
// of the catalog.
const props = defineProps<{ game: string; code?: string }>()
const game = toRef(props, 'game')
const gameName = useGameName(game)
const scoped = computed(() => !!props.code)

// The set + type filters live in the URL. reka's Select reserves '' for "no selection", so an
// `all` sentinel means "no filter"; writes merge into the query and reset paging.
const route = useRoute()
const router = useRouter()
const ALL = 'all'
function patchFilter(key: 'set' | 'type', value: string) {
  const next: LocationQueryRaw = { ...route.query }
  if (value === ALL) delete next[key]
  else next[key] = value
  delete next.page
  router.replace({ query: next })
}
function readFilter(key: 'set' | 'type'): string {
  const raw = route.query[key]
  return typeof raw === 'string' && raw ? raw : ''
}
const setFilter = computed(() => readFilter('set'))
const typeFilter = computed(() => readFilter('type'))
const setSelect = computed({
  get: () => setFilter.value || ALL,
  set: (value: string) => patchFilter('set', value),
})
const typeSelect = computed({
  get: () => typeFilter.value || ALL,
  set: (value: string) => patchFilter('type', value),
})

// The active set: the scoped route's `code`, else the in-URL set filter (any `?set=` is ignored
// in scoped mode, where the set `<Select>` is hidden).
const effectiveSet = computed(() => (scoped.value ? (props.code ?? '') : setFilter.value))

// Span the set's whole catalog group — its root plus every related sub-set — the precon mirror
// of the card set page's own `?related=1`, and where the landing's grouped "All decks" lands.
// Only meaningful on a set-scoped route: the all-decks view already spans every set.
const includeRelated = computed(() => scoped.value && route.query.related === '1')
// One set actually on screen. Not the same as `scoped`: a spanned group is a set-scoped route
// showing several sets, so it behaves like the all-decks view for grouping purposes.
const singleSet = computed(() => scoped.value && !includeRelated.value)

// Page, name search and sort live in the URL, shared with every other browse view. The
// sorts are the API's own vocabulary — newest first (the default: a precon browser is
// mostly "what came out recently"), by name, or by price (most valuable first; the server
// parks unpriced decks last).
//
// A signed-in reader gets two more (issue #762): "closest to complete" and "cheapest to
// finish", which rank the same filtered decks against their collection. Those swap the grid's
// source for the authed ranking read — the public read and its CDN-cached payload stay exactly
// as they are, never carrying a per-user field. The choice is the same `?sort=`, so it survives
// a reload; a signed-out visitor landing on such a URL reads the default sort instead (the
// options are offered while the session is still restoring, so a signed-in reload doesn't
// flash the public grid first).
const PUBLIC_SORTS = ['released', 'name', 'price']
const auth = useAuthStore()
const rankingOffered = computed(() => !auth.sessionResolved || auth.isAuthenticated)
const sortOptions = computed(() =>
  rankingOffered.value ? [...PUBLIC_SORTS, ...BUILDABLE_SORTS.map((s) => s.value)] : PUBLIC_SORTS,
)
const { page, searchInput, query, sort } = useCardSearch('released', sortOptions)
const ranked = computed(() => isBuildableSort(sort.value))
const rankSort = computed<BuildableSort>(() => (isBuildableSort(sort.value) ? sort.value : 'share'))

// How the decks are laid out, as a URL mode (`?view=`) so it's shareable and survives a
// reload — the card set view's own treatment of by-drop.
//
// Switching restarts paging: a page of groups and a page of decks don't mean the same thing,
// so carrying the number across would land you nowhere near where you were.
type PreconView = 'sets' | 'types' | 'all'

const VIEW_OPTIONS: { value: PreconView; label: string }[] = [
  { value: 'sets', label: 'By set' },
  { value: 'types', label: 'By deck type' },
  { value: 'all', label: 'No grouping' },
]

// Which groupings this route can offer at all — each is dropped where it answers nothing:
//
// * A **single set** grouped by set is one group. What makes 70 decks readable there is the
//   type split (Marvel ships 51 Jumpstart themes beside 12 Box Sets and 5 Welcome Decks).
// * **All decks** grouped by type is every set's decks poured into ~40 buckets, which loses
//   the one landmark a precon actually has — the set that published it.
//
// A **spanned group** (`?related=1`) is the only route that offers all three: it holds a
// handful of sets, so both splits say something.
const viewOptions = computed(() =>
  VIEW_OPTIONS.filter((option) => {
    if (singleSet.value && option.value === 'sets') return false
    if (!scoped.value && option.value === 'types') return false
    return true
  }),
)

// The **defaults differ by route**, because the useful answer does. Anything set-scoped opens
// by deck type — on one set that's the only split, and on a spanned group the sub-sets are
// mostly *why* the types differ ("Commander" is a whole sub-set), so type is the sharper cut.
// The all-decks view opens by set: 2,274 decks flat is a wall with no landmarks.
const DEFAULT_VIEW = computed<PreconView>(() => (scoped.value ? 'types' : 'sets'))
const view = computed<PreconView>(() => {
  const raw = route.query.view
  // Read straight off the offered options, so a mode this route hides can't be reached by
  // hand-writing the query either — the two can't drift apart.
  return (
    viewOptions.value.map((option) => option.value).find((mode) => mode === raw) ??
    DEFAULT_VIEW.value
  )
})
// A ranking is one order across every deck, so it is always the flat grid (the grouping menu
// hides while it's on; the `?view=` you had comes back when you pick a public sort again).
const grouped = computed(() => !ranked.value && view.value !== 'all')
const grouping = computed<PreconGrouping>(() => (view.value === 'sets' ? 'set' : 'type'))
const viewModel = computed({
  get: () => view.value,
  set: (next: string) => {
    const query: LocationQueryRaw = { ...route.query }
    // The route's own default is the absent state, so a shared URL carries only a deliberate
    // choice and the default can change without breaking old links.
    if (next === DEFAULT_VIEW.value) delete query.view
    else query.view = next
    delete query.page
    router.replace({ query })
  },
})
const viewLabel = computed(
  () => VIEW_OPTIONS.find((option) => option.value === view.value)?.label ?? 'Grouping',
)

const facetsQuery = usePreconFacetsQuery(game)
const typeOptions = computed(() => facetsQuery.data.value?.data.types ?? [])
const setOptions = computed(() => facetsQuery.data.value?.data.sets ?? [])
const scopedSetRef = computed(() => setOptions.value.find((s) => s.code === props.code))
const setName = computed(
  () => scopedSetRef.value?.name ?? props.code?.toUpperCase() ?? props.code ?? '',
)
const heading = computed(() =>
  scoped.value
    ? includeRelated.value
      ? `${setName.value} & related sets`
      : setName.value
    : 'All decks',
)

const listOptions = {
  page,
  query,
  set: effectiveSet,
  includeRelated,
  type: typeFilter,
  sort,
}
// Both views are mounted, but only the one on screen fetches: TanStack keeps the other's last
// data cached, so toggling back paints instantly, while `enabled` stops the hidden view from
// firing a second request for every load and every filter change.
const preconsQuery = usePreconsQuery(game, {
  ...listOptions,
  enabled: computed(() => !grouped.value && !ranked.value),
})
const groupsQuery = usePreconGroupsQuery(game, { ...listOptions, enabled: grouped }, grouping)
// The ranking: the same filters and paging, the reader's collection behind the order.
const rankedQuery = useBuildablePreconsQuery(game, {
  ...listOptions,
  sort: rankSort,
  pageSize: PRECON_PAGE_SIZE,
  enabled: ranked,
})
const activeQuery = computed(() =>
  ranked.value ? rankedQuery : grouped.value ? groupsQuery : preconsQuery,
)

const precons = computed(() => preconsQuery.data.value?.data ?? [])
const groups = computed(() => groupsQuery.data.value?.data ?? [])
const rankedRows = computed(() => rankedQuery.data.value?.data ?? [])
const total = computed(() => activeQuery.value.data.value?.total ?? 0)
// The count line names what a page actually holds: groups in a grouped view (in the noun that
// grouping counts), decks in the flat one.
const totalLabel = computed(() => {
  if (!grouped.value)
    return `${total.value.toLocaleString()} ${total.value === 1 ? 'deck' : 'decks'}`
  const noun = grouping.value === 'set' ? 'set' : 'deck type'
  const heads = `${total.value.toLocaleString()} ${total.value === 1 ? noun : `${noun}s`}`
  const decks = groups.value.reduce((sum, group) => sum + group.deck_count, 0)
  return decks
    ? `${heads} · ${decks.toLocaleString()} ${decks === 1 ? 'deck' : 'decks'} on this page`
    : heads
})
const resultsTop = ref<HTMLElement | null>(null)

useClampPage(page, () => ({
  ready: activeQuery.value.isSuccess.value,
  total: total.value,
  pageSize: grouped.value ? PRECON_GROUP_PAGE_SIZE : PRECON_PAGE_SIZE,
}))

usePageMeta({
  title: () =>
    scoped.value
      ? `${heading.value} preconstructed decks — ${gameName.value}`
      : `All ${gameName.value} preconstructed decks`,
  description: () =>
    scoped.value
      ? `Every preconstructed ${gameName.value} deck from ${heading.value} — full decklists, ` +
        `prices, and one-click copying into your own decks on TCGLense.`
      : `Browse and filter every preconstructed ${gameName.value} deck — Commander decks, ` +
        `Planeswalker and Challenger decks, Jumpstart themes and intro packs — with full ` +
        `decklists and prices on TCGLense.`,
  canonicalPath: () =>
    scoped.value
      ? `/decks/${game.value}/precons/sets/${props.code}`
      : `/decks/${game.value}/precons/all`,
})
</script>

<template>
  <div class="mx-auto max-w-page px-4 py-10">
    <PageBreadcrumbs
      :items="[
        { label: 'Decks', to: '/decks' },
        { label: gameName, to: `/decks/${game}` },
        { label: 'Preconstructed', to: `/decks/${game}/precons` },
        { label: heading },
      ]"
    />

    <header class="mb-4 flex flex-wrap items-start justify-between gap-3">
      <div>
        <h1 class="text-3xl font-semibold tracking-tight">{{ heading }}</h1>
        <p class="text-muted-foreground mt-1 text-sm">
          Open one to see the full list, or copy it into your own decks.
        </p>
        <!-- The way back out of a spanned group. The landing is the only way in, so the
             single-set page needs no matching "span the group" link of its own. -->
        <RouterLink
          v-if="includeRelated"
          :to="`/decks/${game}/precons/sets/${code}`"
          class="text-muted-foreground hover:text-foreground mt-1 inline-block text-sm underline underline-offset-4"
        >
          View just {{ setName }}
        </RouterLink>
      </div>
      <RouterLink :class="buttonVariants({ variant: 'outline' })" :to="`/decks/${game}`">
        <Layers class="size-4" aria-hidden="true" /> Your decks
      </RouterLink>
    </header>

    <StickySearchBar>
      <div class="flex flex-wrap items-center gap-2">
        <CardSearchBox
          v-model="searchInput"
          placeholder="Search preconstructed decks…"
          aria-label="Search preconstructed decks"
          class="min-w-48 flex-1"
        />
        <Select v-model="typeSelect">
          <SelectTrigger size="sm" class="w-48" aria-label="Filter by deck type">
            <SelectValue placeholder="All types" />
          </SelectTrigger>
          <SelectContent>
            <SelectItem :value="ALL">All types</SelectItem>
            <SelectItem v-for="t in typeOptions" :key="t.type" :value="t.type">
              {{ t.type }} ({{ t.count }})
            </SelectItem>
          </SelectContent>
        </Select>
        <!-- The set filter is an in-page filter on the all-decks view; the set-scoped view is
             pinned to its set, so it hides the select entirely. -->
        <Select v-if="!scoped" v-model="setSelect">
          <SelectTrigger size="sm" class="w-44" aria-label="Filter by set">
            <SelectValue placeholder="All sets" />
          </SelectTrigger>
          <SelectContent>
            <SelectItem :value="ALL">All sets</SelectItem>
            <SelectItem v-for="s in setOptions" :key="s.code" :value="s.code">
              {{ s.name ?? s.code.toUpperCase() }} ({{ s.count }})
            </SelectItem>
          </SelectContent>
        </Select>
        <Select v-model="sort">
          <!-- w-48 (not w-36): "Price (high → low)" needs the room, and it matches the
               type filter beside it. -->
          <SelectTrigger size="sm" class="w-48" aria-label="Sort decks">
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            <SelectItem value="released">Newest first</SelectItem>
            <SelectItem value="name">Name (A–Z)</SelectItem>
            <SelectItem value="price">Price (high → low)</SelectItem>
            <SelectItem
              v-for="s in rankingOffered ? BUILDABLE_SORTS : []"
              :key="s.value"
              :value="s.value"
            >
              {{ s.label }}
            </SelectItem>
          </SelectContent>
        </Select>
      </div>
    </StickySearchBar>

    <div class="mt-4 mb-6 flex flex-wrap items-center justify-between gap-3">
      <p class="text-muted-foreground text-sm">
        <template v-if="activeQuery.isFetching.value && !total">Searching…</template>
        <template v-else-if="activeQuery.isFetching.value && activeQuery.isPlaceholderData.value">
          <UpdatingCue />
        </template>
        <template v-else>{{ totalLabel }}</template>
        <template v-if="query"> matching “{{ query }}”</template>
      </p>
      <!-- How the decks are laid out. A menu rather than the by-drop view's two-button
           toggle, because there are three answers here (and two on a set page). -->
      <RadioSelectMenu
        v-if="!ranked"
        v-model="viewModel"
        :options="viewOptions"
        label="Grouping"
        :trigger-icon="LayoutGrid"
        :trigger-label="viewLabel"
        content-class="w-44"
      />
    </div>

    <!-- What the ranking counts, stated where it's in force. -->
    <p v-if="ranked" class="text-muted-foreground -mt-3 mb-6 text-xs">{{ BUILDABLE_RULES_NOTE }}</p>

    <LoadingRow v-if="activeQuery.isPending.value" label="Loading preconstructed decks…" />
    <p v-else-if="activeQuery.isError.value" class="text-destructive py-12">
      <template v-if="ranked"
        >Couldn't rank the decks against your collection. Please retry.</template
      >
      <template v-else>Couldn't load preconstructed decks. Please retry.</template>
    </p>
    <p v-else-if="!total" class="text-muted-foreground py-12">No preconstructed decks found.</p>

    <template v-else>
      <div ref="resultsTop" class="scroll-mt-40 sm:scroll-mt-24" />
      <!-- Top pager mirrors the one below (#264) so a long grid can be paged from the top too. -->
      <div class="mb-6">
        <CardPagination
          v-model:page="page"
          :page-size="grouped ? PRECON_GROUP_PAGE_SIZE : PRECON_PAGE_SIZE"
          :total="total"
          :loading="activeQuery.isPlaceholderData.value"
          :scroll-target="resultsTop"
        />
      </div>
      <UpdatingOverlay :loading="activeQuery.isPlaceholderData.value">
        <!-- Grouped: one heading per group — a set (linking to its own page) or a deck type —
             then its decks in the same tile grid the flat view uses. -->
        <div v-if="grouped">
          <!-- Through the same section component the card catalog's by-drop and by-treatment
               groupings use, which is what `PreconGroup` carries the drop shape for — so these
               collapse exactly like those, and the anchor/`scroll-mt` behaviour comes free.
               Keyed on the grouping too, so switching by-set <-> by-type remounts the sections
               open rather than carrying a collapse across two different meanings of "group". -->
          <DropSection
            v-for="group in groups"
            :key="`${grouping}:${group.slug}`"
            :drop="group"
            :count="group.deck_count"
            noun="deck"
            :to="group.set_code ? `/decks/${game}/precons/sets/${group.set_code}` : undefined"
          >
            <template v-if="group.released_at" #meta>
              <span class="text-muted-foreground text-sm font-normal tabular-nums">
                {{ group.released_at }}
              </span>
            </template>
            <div class="grid gap-3 sm:grid-cols-2 lg:grid-cols-3">
              <PreconTile
                v-for="precon in group.decks"
                :key="precon.slug"
                :precon="precon"
                :game="game"
              />
            </div>
          </DropSection>
        </div>

        <!-- Ranked: the same tile, with how much of it the reader holds beneath the facts. -->
        <div v-else-if="ranked" class="grid gap-3 sm:grid-cols-2 lg:grid-cols-3">
          <PreconTile
            v-for="row in rankedRows"
            :key="row.precon.slug"
            :precon="row.precon"
            :game="game"
          >
            <PreconBuildableLine :row="row" />
          </PreconTile>
        </div>

        <div v-else class="grid gap-3 sm:grid-cols-2 lg:grid-cols-3">
          <PreconTile v-for="precon in precons" :key="precon.slug" :precon="precon" :game="game" />
        </div>
      </UpdatingOverlay>
      <div class="mt-10">
        <CardPagination
          v-model:page="page"
          :page-size="grouped ? PRECON_GROUP_PAGE_SIZE : PRECON_PAGE_SIZE"
          :total="total"
          :loading="activeQuery.isPlaceholderData.value"
          :scroll-target="resultsTop"
        />
      </div>
    </template>
  </div>
</template>
