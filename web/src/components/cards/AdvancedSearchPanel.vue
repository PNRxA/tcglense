<script setup lang="ts">
import { computed } from 'vue'
import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover'
import FilterFields from './filters/FilterFields.vue'
import FiltersButton from './filters/FiltersButton.vue'
import { activeFilterCount } from '@/lib/searchBuilder'

// The filter fields behind a Filters button: every search box without a filter column beside
// it (a sealed product's cards, and the browse pages below xl — see BrowseFrame).
const query = defineModel<string>({ required: true })

// The tag controls fetch their suggestions per game. Every surface mounting the panel is
// MTG-scoped today (the panel's whole syntax is), so the default keeps the call sites
// untouched; a future TCG passes its own slug.
withDefaults(defineProps<{ game?: string }>(), { game: 'mtg' })

const activeCount = computed(() => activeFilterCount(query.value))

// A Select's dropdown is portalled to <body>, so interacting with it reads as "outside"
// the popover and would dismiss the whole panel. The art-tag browser dialog (and its
// overlay) is portalled the same way. Keep the panel open in those cases; a genuine
// outside click (or Escape) still closes it.
function keepOpenForSelect(event: {
  detail?: { originalEvent?: Event }
  preventDefault: () => void
}) {
  const target = event.detail?.originalEvent?.target as HTMLElement | null | undefined
  if (
    target?.closest(
      '[data-slot="select-content"], [data-slot="dialog-content"], [data-slot="dialog-overlay"]',
    )
  )
    event.preventDefault()
}
</script>

<template>
  <Popover>
    <PopoverTrigger as-child>
      <FiltersButton :count="activeCount" />
    </PopoverTrigger>
    <PopoverContent
      align="end"
      class="max-h-[min(calc(var(--reka-popover-content-available-height)-var(--app-bottom-offset)-0.5rem),40rem)] w-80 max-w-[calc(100vw-1rem)] overflow-y-auto"
      @pointer-down-outside="keepOpenForSelect"
      @focus-outside="keepOpenForSelect"
    >
      <FilterFields v-model="query" :game="game" />
    </PopoverContent>
  </Popover>
</template>
