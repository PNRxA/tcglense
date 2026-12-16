<script setup lang="ts" generic="T">
import { computed, ref } from 'vue'
import { ChevronDown, ChevronUp } from '@lucide/vue'
import { REPRINT_LIST_COLLAPSED } from '@/lib/reprints'

// One reprint ranking: a card with its heading, a one-line caption saying what the list is and
// how it's ordered, an optional count line ("Top 25 of 1,204"), then the rows — each rendered by
// the caller's `row` slot — or a quiet empty line. Long lists rest at the first
// `REPRINT_LIST_COLLAPSED` rows behind a "Show all" control (the trends movers' disclosure idiom),
// so a 25-row list doesn't push the next section off the screen.
const props = defineProps<{
  title: string
  caption: string
  items: readonly T[]
  itemKey: (item: T) => string
  emptyText: string
  /** A line under the caption, e.g. "The top 25 of 1,204". */
  countLine?: string | null
}>()

const expanded = ref(false)
const canExpand = computed(() => props.items.length > REPRINT_LIST_COLLAPSED)
const shown = computed(() =>
  expanded.value ? props.items : props.items.slice(0, REPRINT_LIST_COLLAPSED),
)
</script>

<template>
  <section class="bg-card min-w-0 rounded-xl border p-4 shadow-sm">
    <h2 class="text-base font-semibold">{{ title }}</h2>
    <p class="text-muted-foreground mt-0.5 text-xs">{{ caption }}</p>
    <p v-if="countLine && items.length" class="text-muted-foreground mt-0.5 text-xs tabular-nums">
      {{ countLine }}
    </p>
    <ol v-if="items.length" class="mt-3 divide-y">
      <li v-for="item in shown" :key="itemKey(item)">
        <slot name="row" :item="item" />
      </li>
    </ol>
    <p v-else class="text-muted-foreground mt-3 text-sm">{{ emptyText }}</p>
    <div v-if="canExpand" class="mt-2 flex justify-center">
      <button
        type="button"
        class="text-muted-foreground hover:text-foreground inline-flex items-center gap-1 rounded-md px-2 py-1 text-xs font-medium"
        :aria-expanded="expanded"
        @click="expanded = !expanded"
      >
        <component :is="expanded ? ChevronUp : ChevronDown" class="size-3.5" aria-hidden="true" />
        {{ expanded ? 'Show less' : `Show all ${items.length}` }}
      </button>
    </div>
  </section>
</template>
