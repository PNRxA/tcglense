<script setup lang="ts">
import { computed, ref } from 'vue'
import { ChevronDown, ChevronUp } from '@lucide/vue'
import { RouterLink } from 'vue-router'
import type { AlmanacFunctionTag } from '@/lib/api'
import { formatCount, formatShare, humanise } from '@/lib/almanac'
import { tagSearchLocation } from '@/lib/universalSearch'

// The most common function tags as ranked horizontal bars: label, the tag's description on a
// second line, its cards and share of every counted card, the bar scaled to the top tag. Each
// row runs the `otag:` card search. The first `collapsed` show; the rest behind a toggle. Two
// columns on a wide screen, ranked down the first and then the second.
const props = withDefaults(
  defineProps<{ game: string; tags: readonly AlmanacFunctionTag[]; collapsed?: number }>(),
  { collapsed: 15 },
)

const expanded = ref(false)
const shown = computed(() => (expanded.value ? props.tags : props.tags.slice(0, props.collapsed)))
const top = computed(() => Math.max(...props.tags.map((t) => t.share), 0))
const width = (share: number) => `${top.value ? Math.max(1, (share / top.value) * 100) : 0}%`
</script>

<template>
  <div>
    <ol class="gap-x-8 lg:columns-2">
      <li v-for="(tag, i) in shown" :key="tag.slug" class="break-inside-avoid" :data-tag="tag.slug">
        <RouterLink
          :to="tagSearchLocation(game, 'oracle', tag.slug)"
          class="group hover:bg-muted/50 -mx-2 grid grid-cols-[1.5rem_minmax(0,1fr)_auto] items-center gap-x-3 rounded-md px-2 py-1.5"
          :title="tag.description ?? undefined"
        >
          <span class="text-muted-foreground text-right text-xs tabular-nums">{{ i + 1 }}</span>
          <span class="min-w-0">
            <span class="block truncate text-sm font-medium group-hover:underline">
              {{ humanise(tag.label) }}
            </span>
            <span v-if="tag.description" class="text-muted-foreground block truncate text-xs">
              {{ tag.description }}
            </span>
            <span class="bg-muted mt-1 block h-1.5 overflow-hidden rounded-full" aria-hidden="true">
              <span
                class="block h-full rounded-full"
                :style="{ width: width(tag.share), backgroundColor: 'var(--chart-1)' }"
              />
            </span>
          </span>
          <span class="text-right text-xs tabular-nums">
            <span class="block text-sm font-semibold">{{ formatShare(tag.share) }}</span>
            <span class="text-muted-foreground block">
              {{ formatCount(tag.cards) }} {{ tag.cards === 1 ? 'card' : 'cards' }}
            </span>
          </span>
        </RouterLink>
      </li>
    </ol>
    <button
      v-if="tags.length > collapsed"
      type="button"
      class="text-muted-foreground hover:text-foreground mt-2 inline-flex items-center gap-1 text-sm"
      :aria-expanded="expanded"
      @click="expanded = !expanded"
    >
      <component :is="expanded ? ChevronUp : ChevronDown" class="size-4" aria-hidden="true" />
      {{ expanded ? `Show the top ${collapsed}` : `Show all ${tags.length}` }}
    </button>
  </div>
</template>
