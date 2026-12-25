<script setup lang="ts">
import { computed, ref, toRef, useTemplateRef, watch } from 'vue'
import { CalendarClock, ChartColumn } from '@lucide/vue'
import PageBreadcrumbs from '@/components/PageBreadcrumbs.vue'
import { Button } from '@/components/ui/button'
import UpdatingCue from '@/components/cards/UpdatingCue.vue'
import BrowseFrame from '@/components/cards/BrowseFrame.vue'
import BrowseHeader from '@/components/cards/BrowseHeader.vue'
import CardGrid from '@/components/cards/CardGrid.vue'
import CardGridSkeleton from '@/components/cards/CardGridSkeleton.vue'
import CardExportMenu from '@/components/cards/CardExportMenu.vue'
import CardSearchBox from '@/components/cards/CardSearchBox.vue'
import CardSizeMenu from '@/components/cards/CardSizeMenu.vue'
import CardSortMenu from '@/components/cards/CardSortMenu.vue'
import DropSection from '@/components/cards/DropSection.vue'
import GroupViewToggle from '@/components/cards/GroupViewToggle.vue'
import SetScopeBar from '@/components/cards/SetScopeBar.vue'
import SetStatsPanel from '@/components/sets/SetStatsPanel.vue'
import { searchErrorMessage, useCardSearch, useDropFilter } from '@/composables/useCardSearch'
import {
  CARD_PAGE_SIZE,
  DROP_PAGE_SIZE,
  SUBTYPE_PAGE_SIZE,
  useGameName,
  useSetCardsQuery,
  useSetDropsQuery,
  useSetQuery,
  useSetSubtypesQuery,
} from '@/composables/useCatalog'
import { useClampPage } from '@/composables/useClampPage'
import { useCurrency } from '@/composables/useCurrency'
import { useOwnedCounts } from '@/composables/useCollection'
import { useSetGrouping } from '@/composables/useSetGrouping'
import { useWishlistCounts } from '@/composables/useWishlist'
import { SET_DEFAULT_SORT, SET_SORT_OPTIONS } from '@/lib/cardSort'
import { type Card } from '@/lib/api'
import { isNotFound, pageMetaOptions, setPageMeta } from '@/lib/pageMeta'
import { usePageMeta } from '@/lib/seo'
import { formatReleaseLabel } from '@/lib/releaseDate'

const props = defineProps<{ game: string; code: string }>()
const game = toRef(props, 'game')
const code = toRef(props, 'code')

// Related-sub-set grouping + the "view all together" / "view just one set" scope nav +
// the grouped view (Secret Lair drops or card sub-types), all keyed off the (game-cached)
// full set list. `groupMode`/`grouped` and `setsPending` come from that same list, which
// the flat card fetch below gates on — so a grouped set is known up front (no flat-grid
// flash, no throwaway fetch).
const {
  group,
  relatedCount,
  hasRelated,
  includeRelated,
  groupMode,
  grouped,
  dropNoun,
  groupLabel,
  setsWord,
  scopeBarProps,
  setsPending,
  setIncludeRelated,
  viewSingleSet,
  setGroupView,
} = useSetGrouping(game, code)

// Page, search and sort live in the URL query (alongside the related/from scope), so
// they survive opening a card and pressing Back. Routing to a different set lands on
// a fresh URL, so it starts clean. Committing a sort while grouped leaves the fixed-order
// grouped view for the flat sorted grid (?view=all), folded into the same write — and sheds
// the by-drop ?drop= filter, matching setGroupView's flat switch (it's inert on the flat grid).
const { page, searchInput, query, sort } = useCardSearch(
  SET_DEFAULT_SORT,
  SET_SORT_OPTIONS.map((option) => option.value),
  () => (grouped.value ? { view: 'all', drop: undefined } : {}),
)

// The grouped view breaks down into either Secret Lair drops or card sub-types (never
// both — see `groupMode`). Split the flag so the drops-only bits (the drop-title filter)
// stay drops-only.
const byDrop = computed(() => grouped.value && groupMode.value === 'drops')
const bySubtype = computed(() => grouped.value && groupMode.value === 'subtypes')

// The by-drop "filter drops by name" box, backed by ?drop= (orthogonal to the card
// search ?q above): q narrows the cards within each drop, this narrows the drops by
// their curated title. Only rendered in the by-drop view; passing `byDrop` lets it
// drop a mid-debounce keystroke when the view leaves by-drop (so a half-typed filter
// can't land a phantom ?drop= on the flat view's URL).
const { dropInput, dropQuery } = useDropFilter(byDrop)

const gameName = useGameName(game)
const setQuery = useSetQuery(game, code)

const set = computed(() => setQuery.data.value)

// Title (the set's name), description and canonical — lib/pageMeta.ts, which the API mirrors
// when it serves this URL's HTML. An unknown code (the fetch's 404) is a soft 404: `noindex`.
const meta = computed(() =>
  setPageMeta(game.value, code.value, set.value, isNotFound(setQuery.error.value)),
)
usePageMeta(pageMetaOptions(() => meta.value))

const cardsQuery = useSetCardsQuery(game, code, {
  page,
  query,
  sort,
  defaultSort: SET_DEFAULT_SORT,
  includeRelated,
  // Skip the flat list while a grouped view is active, and wait for the set list to
  // settle first — it's what tells us whether this set is grouped (and resolves the
  // related grouping), so we never fire a throwaway flat request that a cold-loaded
  // grouped / related link would immediately discard.
  enabled: computed(() => !grouped.value && !setsPending.value),
})

// The two grouped data sources — Secret Lair drops and card sub-types. Both hooks are
// called unconditionally (composables can't be conditional); their `enabled` gates pick
// the one matching this set's `groupMode`, so only the active one ever fetches.
const dropsQuery = useSetDropsQuery(game, code, { page, query, drop: dropQuery, enabled: byDrop })
const subtypesQuery = useSetSubtypesQuery(game, code, { page, query, enabled: bySubtype })
// The active grouped query, picked by reference so its reactive fields stay live.
const groupQuery = computed(() => (bySubtype.value ? subtypesQuery : dropsQuery))

const cards = computed(() => cardsQuery.data.value?.data ?? [])
const total = computed(() => cardsQuery.data.value?.total ?? 0)
// The active grouped view's groups (drops or sub-types) and their count. Paginated by
// group, so `groupTotal` is a group count, not a card count.
const groups = computed(() => groupQuery.value.data.value?.data ?? [])
const groupTotal = computed(() => groupQuery.value.data.value?.total ?? 0)
const groupPageSize = computed(() => (bySubtype.value ? SUBTYPE_PAGE_SIZE : DROP_PAGE_SIZE))
// keepPreviousData holds the prior page while the next loads; drives the "Updating…" cue.
const groupLoading = computed(() => groupQuery.value.isPlaceholderData.value)
// Every card visible on the current page — the flat grid's cards, or all the groups'
// cards in a grouped view — so a single owned-counts lookup drives the collection
// badges on whichever grid(s) render below.
const visibleCards = computed<Card[]>(() =>
  grouped.value ? groups.value.flatMap((group) => group.cards) : cards.value,
)
const { ownership } = useOwnedCounts(game, visibleCards)
// Wish-list wanted counts for the same cards — a Heart chip flags wishlisted cards (#364).
const { ownership: wishlistOwnership } = useWishlistCounts(game, visibleCards)

// Each by-drop header shows the drop's "cheapest prints" total — for each card in the drop,
// its cheapest printing anywhere in the catalog, summed server-side
// (DropGroup.cheapest_prints_usd) — rendered in the viewer's display currency (null when
// nothing in the drop is priced). Read straight off the drops query (only drops carry the
// field), which in the by-drop view *is* `groups`, so the array aligns index-for-index with
// the section v-for below (#456).
const money = useCurrency()
const printsTotals = computed(() =>
  (dropsQuery.data.value?.data ?? []).map((drop) => money.formatUsd(drop.cheapest_prints_usd)),
)

// Each by-drop header also shows the drop's release date (DropGroup.released_at, derived
// server-side from the drop's cards — they share one street date). A future date reads as
// "Releases …" so a freshly-previewed Scryfall drop shows when it's due; a past one as
// "Released …" — the shared `formatReleaseLabel` (short month here). Index-aligned to `groups`
// in the by-drop view, exactly like `printsTotals`.
const releaseDates = computed(() =>
  (dropsQuery.data.value?.data ?? []).map((drop) => formatReleaseLabel(drop.released_at, 'short')),
)

// The list's loading / error / empty state reads from whichever query drives the current
// view. cardsQuery waits on the set list, so an as-yet-undecided grouped set shows the
// active query's own pending state (no flat-grid flash), while keepPreviousData still
// carries the prior set's cards smoothly across navigation.
const listPending = computed(() =>
  grouped.value ? groupQuery.value.isPending.value : cardsQuery.isPending.value,
)
const listError = computed(() =>
  grouped.value ? groupQuery.value.error.value : cardsQuery.error.value,
)
const listIsError = computed(() =>
  grouped.value ? groupQuery.value.isError.value : cardsQuery.isError.value,
)
// Refetching over stale results (page/filter change held by keepPreviousData): drives an
// honest "Updating…" cue on the count line rather than silently showing the old total.
const updating = computed(() =>
  grouped.value
    ? groupQuery.value.isFetching.value && groupLoading.value
    : cardsQuery.isFetching.value && cardsQuery.isPlaceholderData.value,
)
const isEmpty = computed(() =>
  grouped.value ? groups.value.length === 0 : cards.value.length === 0,
)

// The active view sets the pagination unit: groups (grouped) or printings (flat).
useClampPage(page, () =>
  grouped.value
    ? {
        ready: groupQuery.value.isSuccess.value,
        total: groupTotal.value,
        pageSize: groupPageSize.value,
      }
    : { ready: cardsQuery.isSuccess.value, total: total.value, pageSize: CARD_PAGE_SIZE },
)

// When folding in related sets, the page is rooted at the group's main set.
const heading = computed(() =>
  includeRelated.value && group.value
    ? group.value.main.name
    : (set.value?.name ?? code.value.toUpperCase()),
)
const countLabel = computed(() => {
  // A grouped view counts its groups (drops or sub-types); the flat view counts card
  // printings. The by-drop view has two filters — the drop-title box (dropQuery) and the
  // card search (q) — so its "matching …" suffix reflects whichever is active (the drop
  // filter reads first, as it's what the drop count directly narrows).
  const [n, singular] = grouped.value
    ? [groupTotal.value, bySubtype.value ? 'sub-type' : dropNoun.value]
    : [total.value, 'printing']
  const active = byDrop.value ? dropQuery.value || query.value : query.value
  if (!n && !active) return ''
  const label = `${n.toLocaleString()} ${n === 1 ? singular : `${singular}s`}`
  return active ? `${label} matching “${active}”` : label
})
// A malformed search query comes back as 422; surface its message inline.
const searchError = computed(() => searchErrorMessage(listError.value))

// The set's stats open from a button in the title row, so a closed panel costs no row. Another
// set starts closed again.
const statsOpen = ref(false)
watch(code, () => (statsOpen.value = false))

// Closing the panel from its own header unmounts the button that was pressed, so focus goes back
// to the one that opened it rather than being dropped at the top of the page.
const statsButton = useTemplateRef('statsButton')
function onStatsExpanded(open: boolean) {
  statsOpen.value = open
  if (!open) (statsButton.value?.$el as HTMLElement | undefined)?.focus()
}
</script>

<template>
  <div class="mx-auto max-w-page px-4 pt-6 pb-10">
    <PageBreadcrumbs
      :items="[
        { label: 'Cards', to: '/cards' },
        { label: gameName, to: `/cards/${game}` },
        { label: heading },
      ]"
    />

    <p v-if="setQuery.isError.value" class="text-destructive py-12">Set not found.</p>

    <template v-else>
      <BrowseHeader :title="heading">
        <template v-if="includeRelated">{{ relatedCount }} related {{ setsWord }}</template>
        <template v-else>
          <span class="uppercase">{{ code }}</span>
          <template v-if="set?.set_type"> · {{ set.set_type.replace('_', ' ') }}</template>
        </template>
        <template #aside>
          <!-- Its own code only, so the stats step aside while the page folds related sets
               together. -->
          <Button
            v-if="!includeRelated"
            ref="statsButton"
            variant="outline"
            size="sm"
            class="max-md:h-11"
            :aria-expanded="statsOpen"
            @click="statsOpen = !statsOpen"
          >
            <ChartColumn aria-hidden="true" />
            Set stats
          </Button>
          <!-- Fold the set's related sub-sets (tokens, promos, decks, …) into one listing.
               Orthogonal to the by-drop toggle: this scopes across sub-sets, that groups the
               set's own cards. Folding is inherently a flat cross-set listing, so acting on it
               leaves by-drop. -->
          <SetScopeBar
            v-if="hasRelated"
            v-bind="scopeBarProps"
            @toggle="setIncludeRelated"
            @select="viewSingleSet"
          />
        </template>
      </BrowseHeader>

      <SetStatsPanel
        v-if="statsOpen && !includeRelated"
        :expanded="statsOpen"
        :game="game"
        :code="code"
        class="mb-4"
        @update:expanded="onStatsExpanded"
      />

      <!-- Paged by printing (flat) or by group (grouped). -->
      <BrowseFrame
        v-model:search="searchInput"
        v-model:page="page"
        :placeholder="
          includeRelated ? 'Search these sets — c:r, t:land…' : 'Search this set — c:r, t:land…'
        "
        :page-size="grouped ? groupPageSize : CARD_PAGE_SIZE"
        :total="grouped ? groupTotal : total"
        :loading="grouped ? groupLoading : cardsQuery.isPlaceholderData.value"
        :has-results="!listPending && !listIsError && !isEmpty"
        :game="game"
      >
        <template #actions>
          <!-- Picking a sort from a grouped view flips to the flat all-cards grid (a grouped
               view has a fixed order — see the sort's onSortCommit above). -->
          <CardSortMenu v-model="sort" :options="SET_SORT_OPTIONS" />
          <CardSizeMenu compact />
          <!-- Flat view only. Both grouped views serve a *different* endpoint from the
               one the export reuses: `/drops` owns the `?drop=` filter, and `/subtypes`
               parses the search's shaping directives and then discards them, so a
               `q=unique:cards` grid still shows every printing while the export would
               fold them. Either way the file would not be the rows on screen, so the
               button hides rather than lie. -->
          <CardExportMenu
            v-if="!grouped"
            compact
            :game="game"
            :set-code="code"
            :query="query"
            :sort="sort"
            :default-sort="SET_DEFAULT_SORT"
            :include-related="includeRelated"
            :total="total"
            :disabled="isEmpty"
          />
        </template>

        <template #count>
          <UpdatingCue v-if="updating" />
          <template v-else-if="listPending">Loading cards…</template>
          <template v-else>{{ countLabel }}</template>
        </template>

        <!-- The toggle and its drop-name filter show whatever the results are, so a filter that
             narrows to nothing stays visible and clearable. -->
        <template v-if="groupMode" #controls>
          <GroupViewToggle :grouped="grouped" :label="groupLabel" @select="setGroupView" />
          <!-- Filter the drops by their curated Secret Lair title. Server-side (the by-drop view
               paginates over drops), so it narrows the whole set, not just this page. Drops-only:
               the by-treatment view has a small fixed set of sub-types. -->
          <CardSearchBox
            v-if="byDrop"
            v-model="dropInput"
            :placeholder="`Filter ${dropNoun}s by name…`"
            :aria-label="`Filter ${dropNoun}s by name`"
            class="w-56 max-md:[&_input]:h-11"
          />
        </template>

        <CardGridSkeleton v-if="listPending" />
        <p v-else-if="listIsError" class="text-destructive py-12">
          {{ searchError ?? "Couldn't load cards. Please retry." }}
        </p>
        <!-- With both filters active the empty response can't attribute the cause (the card
             search `q` empties drops server-side before the title filter sees them), so name
             neither — just report no match. Each filter alone gets its own precise message. -->
        <p v-else-if="isEmpty && byDrop && dropQuery && query" class="text-muted-foreground py-12">
          No {{ dropNoun }}s match your filters.
        </p>
        <p v-else-if="isEmpty && byDrop && dropQuery" class="text-muted-foreground py-12">
          No {{ dropNoun }}s match “{{ dropQuery }}”.
        </p>
        <p v-else-if="isEmpty && query" class="text-muted-foreground py-12">
          No cards match “{{ query }}”.
        </p>
        <p v-else-if="isEmpty" class="text-muted-foreground py-12">
          No cards in {{ includeRelated ? 'these sets' : 'this set' }} yet.
        </p>

        <!-- Grouped: one section per group (Secret Lair drop or card sub-type). -->
        <template v-else-if="grouped">
          <DropSection
            v-for="(cardGroup, i) in groups"
            :key="`${code}:${cardGroup.slug ?? cardGroup.title}`"
            :drop="cardGroup"
          >
            <!-- Drops only: the release date and the cheapest-prints total, right-aligned in
                 the header. Omitted for sub-type groups; each line omits itself when absent
                 (a drop with no date, or nothing priced). -->
            <template v-if="byDrop && (releaseDates[i] || printsTotals[i])" #meta>
              <span class="flex flex-col items-end gap-0.5 text-right">
                <span
                  v-if="releaseDates[i]"
                  class="inline-flex items-center gap-1 text-sm font-medium"
                  :class="releaseDates[i]?.upcoming ? 'text-primary' : 'text-muted-foreground'"
                >
                  <CalendarClock class="size-3.5 shrink-0" />
                  {{ releaseDates[i]?.label }}
                </span>
                <span v-if="printsTotals[i]" class="text-sm">
                  <span class="text-muted-foreground font-normal">cheapest prints</span>
                  <span class="text-foreground ml-1 font-medium tabular-nums">
                    {{ printsTotals[i] }}
                  </span>
                </span>
              </span>
            </template>
            <CardGrid
              :game="game"
              :cards="cardGroup.cards"
              :ownership="ownership"
              :wishlist="wishlistOwnership"
            />
          </DropSection>
        </template>

        <!-- Flat: the whole set as one collector-ordered grid. -->
        <CardGrid
          v-else
          :game="game"
          :cards="cards"
          :ownership="ownership"
          :wishlist="wishlistOwnership"
        />
      </BrowseFrame>
    </template>
  </div>
</template>
