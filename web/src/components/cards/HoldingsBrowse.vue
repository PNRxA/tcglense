<script setup lang="ts">
import { CalendarClock, X } from '@lucide/vue'
import { buttonVariants } from '@/components/ui/button'
import BrowseFrame from '@/components/cards/BrowseFrame.vue'
import BrowseHeader from '@/components/cards/BrowseHeader.vue'
import CardGrid from '@/components/cards/CardGrid.vue'
import CardGridSkeleton from '@/components/cards/CardGridSkeleton.vue'
import CardSizeMenu from '@/components/cards/CardSizeMenu.vue'
import CardSortMenu from '@/components/cards/CardSortMenu.vue'
import DropSection from '@/components/cards/DropSection.vue'
import GhostToggle from '@/components/cards/GhostToggle.vue'
import GroupViewToggle from '@/components/cards/GroupViewToggle.vue'
import LoadingRow from '@/components/cards/LoadingRow.vue'
import SetScopeBar from '@/components/cards/SetScopeBar.vue'
import UpdatingCue from '@/components/cards/UpdatingCue.vue'
import CollectionGrid from '@/components/collection/CollectionGrid.vue'
import CopiesFilterMenu from '@/components/collection/CopiesFilterMenu.vue'
import type { HoldingsBrowse } from '@/composables/useHoldingsBrowse'
import type { CardListTarget } from '@/composables/useOwnedCountEditor'

// The holding browse page under its breadcrumbs, shared by the four views that run
// `useHoldingsBrowse`: the collection and the wish list, each the user's own and the public
// read-only one. Everything the surfaces differ in is a prop or a slot — `list` (what the
// counts are), `readonly` (a static badge instead of the quick-add editor), `showBulk`, and
// the wording — while what is listed, and in which of the {held, ghost} × {flat, grouped}
// shapes, is the engine's.
const props = withDefaults(
  defineProps<{
    /** The engine's return value; fixed for the page's life (its members are the refs). */
    browse: HoldingsBrowse
    title: string
    list?: CardListTarget
    readonly?: boolean
    /** The bulk (< $1/card) slice beside the total: the collection's, never the wish list's. */
    showBulk?: boolean
    /** The empty state's button that turns ghosts on. */
    revealLabel?: string
  }>(),
  { list: 'collection', readonly: false, showBulk: false, revealLabel: 'Show all cards' },
)
defineSlots<{
  /** Toolbar controls before the size + sort menus (export, buy all). */
  actions?(): unknown
  /** What an unfiltered, held-only page with no cards says. */
  empty(): unknown
}>()

const {
  game,
  code,
  scoped,
  gameName,
  showGhosts,
  setShowGhosts,
  relatedCount,
  hasRelated,
  includeRelated,
  groupMode,
  grouped,
  groupLabel,
  setsWord,
  scopeBarProps,
  setIncludeRelated,
  viewSingleSet,
  setGroupView,
  heading,
  page,
  pageSize,
  searchInput,
  query,
  sort,
  sortOptions,
  entries,
  groups,
  ghostCards,
  ghostGroups,
  ownership,
  ownershipReady,
  ownedMarks,
  collectionCounts,
  wishlistCounts,
  wishlistReady,
  copiesFilter,
  setCopies,
  clearCopies,
  leavingActive,
  clearLeaving,
  heldFilterLabel,
  scopeTotalValue,
  scopeBulkValue,
  scopeCopiesLabel,
  total,
  listPending,
  listIsError,
  searchError,
  updating,
  hasCards,
  listIsFetching,
  countLabel,
  searchPlaceholder,
  loadingLabel,
  errorMessage,
} = props.browse
</script>

<template>
  <div>
    <BrowseHeader :title="title">
      <!-- The scope's own figures, whole-scope only: the engine hides them while the list is
           filtered (issues #119, #125). -->
      <span class="inline-flex flex-wrap items-baseline gap-x-3 tabular-nums">
        <span v-if="scoped && includeRelated">{{ relatedCount }} related {{ setsWord }}</span>
        <span v-else-if="scoped" class="uppercase">{{ code }}</span>
        <span v-if="scopeCopiesLabel">{{ scopeCopiesLabel }}</span>
        <span v-if="scopeTotalValue">
          Total <span class="text-foreground font-medium">{{ scopeTotalValue }}</span>
        </span>
        <span v-if="showBulk && scopeBulkValue">
          Bulk <span class="text-foreground font-medium">{{ scopeBulkValue }}</span>
        </span>
      </span>
      <!-- Fold the set's related sub-sets into one listing, or drop into any single one.
           Composes with show-ghosts; acting on it leaves the grouped view. -->
      <template v-if="hasRelated" #aside>
        <SetScopeBar v-bind="scopeBarProps" @toggle="setIncludeRelated" @select="viewSingleSet" />
      </template>
    </BrowseHeader>

    <BrowseFrame
      v-model:search="searchInput"
      v-model:page="page"
      :placeholder="searchPlaceholder"
      :page-size="pageSize"
      :total="total"
      :loading="updating"
      :has-results="!listPending && !listIsError && hasCards"
    >
      <template #actions>
        <!-- Picking a sort from a grouped view flips to the flat all-cards grid, since a
             grouped view has a fixed order. -->
        <CardSortMenu v-model="sort" :options="sortOptions" />
        <CardSizeMenu compact />
        <slot name="actions" />
      </template>

      <template #count>
        <UpdatingCue v-if="updating" />
        <template v-else-if="listPending">{{ loadingLabel }}</template>
        <template v-else-if="!listIsError">{{ countLabel }}</template>
      </template>

      <template #controls>
        <GroupViewToggle
          v-if="scoped && groupMode"
          :grouped="grouped"
          :label="groupLabel"
          @select="setGroupView"
        />
        <GhostToggle
          :show-ghosts="showGhosts"
          :list="readonly ? undefined : list"
          @toggle="setShowGhosts"
        />
        <!-- Held mode only: the copy-count + finish filter reads held counts, which the
             catalog listing behind show-ghosts doesn't have. -->
        <CopiesFilterMenu
          v-if="!showGhosts"
          :filter="copiesFilter"
          @apply="setCopies"
          @clear="clearCopies"
        />
        <!-- Turned on by a link (the landing's rotation banner), so all the page owes it is
             saying that it is on and taking it off. -->
        <button
          v-if="leavingActive"
          type="button"
          class="border-warning/40 bg-warning/15 text-warning focus-visible:ring-ring inline-flex items-center gap-1.5 rounded-md border px-3 py-1.5 text-sm font-medium outline-none focus-visible:ring-2"
          aria-label="Remove the Leaving Standard filter"
          title="Remove this filter"
          @click="clearLeaving"
        >
          <CalendarClock class="size-4" aria-hidden="true" />
          Leaving Standard
          <X class="size-4" aria-hidden="true" />
        </button>
      </template>

      <CardGridSkeleton v-if="listPending" />
      <p v-else-if="listIsError" class="text-destructive py-12">
        {{ searchError ?? errorMessage }}
      </p>

      <!-- No cards yet but a fetch is still in flight (e.g. clearing a zero-match search:
           keepPreviousData holds the empty page while the list reloads). Keep a loading
           affordance rather than flashing an "empty" state. -->
      <LoadingRow v-else-if="!hasCards && listIsFetching" :label="loadingLabel" />

      <p v-else-if="!hasCards && query" class="text-muted-foreground py-12">
        No cards match “{{ query }}”.
      </p>

      <!-- A held-card filter (copy count, leaving Standard) matched nothing: say so, rather than the empty-holding state
           below, which isn't true (and whose button would leave the filter behind). -->
      <p v-else-if="!hasCards && heldFilterLabel" class="text-muted-foreground py-12">
        No cards {{ heldFilterLabel }}.
      </p>

      <!-- Nothing to show. With ghosts on, the catalog has no cards in scope; otherwise the
           (sub-)holding is empty, so offer the full card list with the rest dimmed. -->
      <div v-else-if="!hasCards" class="text-muted-foreground py-16 text-center">
        <template v-if="showGhosts">
          <p v-if="scoped">No cards in {{ heading }} yet.</p>
          <p v-else>No {{ gameName }} cards found.</p>
        </template>
        <template v-else>
          <p><slot name="empty" /></p>
          <button
            type="button"
            :class="buttonVariants({ variant: 'default' })"
            class="mt-4 inline-flex"
            @click="setShowGhosts(true)"
          >
            {{ revealLabel }}
          </button>
        </template>
      </div>

      <!-- Grouped: one section per group (Secret Lair drop or card sub-type), paginated by
           group. Two typed loops (not one union v-for): held groups render the collection grid
           off the holding's entries, ghost groups the catalog grid off every card. The dim
           waits for the counts (ownershipReady), so held cards don't flash as ghosts. -->
      <template v-else-if="grouped && !showGhosts">
        <DropSection
          v-for="cardGroup in groups"
          :key="`${code}:${cardGroup.slug ?? cardGroup.title}`"
          :drop="cardGroup"
        >
          <CollectionGrid
            :game="game"
            :entries="cardGroup.cards"
            :list="list"
            :collection-counts="collectionCounts"
            :wishlist="wishlistCounts"
            :wishlist-ready="wishlistReady"
            :owned-marks="ownedMarks"
            :readonly="readonly"
          />
        </DropSection>
      </template>
      <template v-else-if="grouped">
        <DropSection
          v-for="cardGroup in ghostGroups"
          :key="`${code}:${cardGroup.slug ?? cardGroup.title}`"
          :drop="cardGroup"
        >
          <CardGrid
            :game="game"
            :cards="cardGroup.cards"
            :ownership="ownership"
            :ghost-unowned="ownershipReady"
            :list="list"
            :collection-counts="collectionCounts"
            :wishlist="wishlistCounts"
            :owned-marks="ownedMarks"
            :readonly="readonly"
          />
        </DropSection>
      </template>

      <!-- Flat: one grid. -->
      <CollectionGrid
        v-else-if="!showGhosts"
        :game="game"
        :entries="entries"
        :list="list"
        :collection-counts="collectionCounts"
        :wishlist="wishlistCounts"
        :wishlist-ready="wishlistReady"
        :owned-marks="ownedMarks"
        :readonly="readonly"
      />
      <CardGrid
        v-else
        :game="game"
        :cards="ghostCards"
        :ownership="ownership"
        :ghost-unowned="ownershipReady"
        :list="list"
        :collection-counts="collectionCounts"
        :wishlist="wishlistCounts"
        :owned-marks="ownedMarks"
        :readonly="readonly"
      />
    </BrowseFrame>
  </div>
</template>
