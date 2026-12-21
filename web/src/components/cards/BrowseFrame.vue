<script setup lang="ts">
import { computed, ref, useId } from 'vue'
import AdvancedSearchPanel from './AdvancedSearchPanel.vue'
import CardPagination from './CardPagination.vue'
import CardSearchBox from './CardSearchBox.vue'
import SearchSyntaxHelp from './SearchSyntaxHelp.vue'
import StickySearchBar from './StickySearchBar.vue'
import UpdatingOverlay from './UpdatingOverlay.vue'
import FilterFields from './filters/FilterFields.vue'
import FiltersButton from './filters/FiltersButton.vue'
import { watchMedia } from '@/lib/playDom'
import { activeFilterCount } from '@/lib/searchBuilder'
import { useFilterColumnStore } from '@/stores/filterColumn'

// The frame every card (and sealed-product) browse page shares, under its title row:
//
//   the sticky toolbar  — search box, Filters, then the page's `actions` (sort, size, export)
//   the filter column   — xl and up, when the visitor keeps it shown; a popover below that
//   the count row       — `count`, the page's own `controls`, a compact pager
//   the default slot    — the grid, or whichever loading / error / empty message stands in
//   the full pager
//
// On a phone only the search box and Filters stay in the sticky bar (one row, so it takes as
// little of the screen as it can) and the actions and controls sit under it. The bar is one row at every
// width, which is what the `scroll-mt-20` here and on DropSection clears.
const search = defineModel<string>('search', { required: true })
const page = defineModel<number>('page', { required: true })
const props = withDefaults(
  defineProps<{
    placeholder: string
    searchLabel?: string
    pageSize: number
    /** What the pager counts: cards, or groups in a grouped view. */
    total: number
    /** The next page is loading over the current one (`isPlaceholderData`). */
    loading?: boolean
    /** Whether there is anything to page through (false = the slot shows a message). */
    hasResults: boolean
    /** Whether `search` takes the card search syntax: the filter fields and the syntax help. */
    cardSyntax?: boolean
    game?: string
  }>(),
  { searchLabel: undefined, loading: false, cardSyntax: true, game: 'mtg' },
)

// Tailwind's `xl` and `md`. Without a media engine (jsdom) the wide toolbar and the popover.
const roomForColumn = ref(false)
watchMedia('(min-width: 80rem)', roomForColumn)
const oneRow = ref(true)
watchMedia('(min-width: 48rem)', oneRow)

const filterColumn = useFilterColumnStore()
const columnShown = computed(() => props.cardSyntax && roomForColumn.value && filterColumn.shown)
const columnId = useId()
const activeCount = computed(() => activeFilterCount(search.value))

// A page change scrolls here, so the new page starts at its own top, clear of the bar (#258).
const resultsTop = ref<HTMLElement | null>(null)
</script>

<template>
  <div>
    <StickySearchBar>
      <div class="flex items-center gap-2 max-md:[&_button]:h-11! md:[&_button]:h-9!">
        <CardSearchBox
          v-model="search"
          :placeholder="placeholder"
          :aria-label="searchLabel ?? 'Search cards'"
          class="min-w-0 flex-1 max-md:[&_input]:h-11"
        >
          <template v-if="cardSyntax" #trailing><SearchSyntaxHelp /></template>
        </CardSearchBox>
        <template v-if="cardSyntax">
          <FiltersButton
            v-if="roomForColumn"
            :count="activeCount"
            :aria-expanded="columnShown"
            :aria-controls="columnShown ? columnId : undefined"
            class="aria-expanded:bg-accent"
            :title="columnShown ? 'Hide filters' : 'Show filters'"
            @click="filterColumn.toggle()"
          />
          <AdvancedSearchPanel v-else v-model="search" :game="game" />
        </template>
        <slot v-if="oneRow" name="actions" />
      </div>
    </StickySearchBar>

    <div
      class="mt-3 md:mt-4"
      :class="columnShown ? 'grid grid-cols-[14rem_minmax(0,1fr)] items-start gap-6' : undefined"
      :data-filter-column="columnShown ? '' : undefined"
    >
      <!-- Under the bar (61px) and as tall as what's left, scrolling on its own. -->
      <aside
        v-if="columnShown"
        :id="columnId"
        aria-label="Filters"
        class="top-safe-16 pb-safe-4 sticky -mx-1 max-h-[calc(100dvh-4rem-var(--safe-top))] overflow-y-auto px-1"
      >
        <FilterFields v-model="search" :game="game" heading="h2" />
      </aside>

      <div class="min-w-0">
        <!-- A phone gets every control in one strip that scrolls sideways, so the cards don't
             start under a stack of button rows. -->
        <div
          v-if="!oneRow"
          class="relative -mx-4 mb-1 flex items-center gap-2 overflow-x-auto px-4 py-1 *:shrink-0 [&_button]:h-11!"
        >
          <slot name="actions" />
          <slot name="controls" />
        </div>
        <div
          ref="resultsTop"
          class="mb-4 flex min-h-8 scroll-mt-20 flex-wrap items-center gap-x-3 gap-y-2"
        >
          <p class="min-w-0 text-sm font-medium break-words tabular-nums">
            <slot name="count" />
          </p>
          <div v-if="oneRow && $slots.controls" class="flex flex-wrap items-center gap-2">
            <slot name="controls" />
          </div>
          <CardPagination
            v-if="hasResults"
            v-model:page="page"
            compact
            class="ml-auto"
            :page-size="pageSize"
            :total="total"
            :loading="loading"
            :scroll-target="resultsTop"
          />
        </div>

        <UpdatingOverlay :loading="loading && hasResults">
          <slot />
        </UpdatingOverlay>

        <CardPagination
          v-if="hasResults"
          v-model:page="page"
          class="mt-10"
          :page-size="pageSize"
          :total="total"
          :loading="loading"
          :scroll-target="resultsTop"
        />
      </div>
    </div>
  </div>
</template>
