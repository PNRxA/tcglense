<script setup lang="ts">
import { computed } from 'vue'
import { Globe, Library, Link2, TriangleAlert } from '@lucide/vue'
import { useCurrency } from '@/composables/useCurrency'
import type { BinderDetail } from '@/lib/api'
import { binderInk, normalizeBinderColor } from '@/lib/binderColor'
import { filledPageCount, usedPositions } from '@/lib/binderPages'

// A binder page's header facts: the colour swatch and kind/public chips, then the counts, the
// gaps (an import's or reserved by hand; owner only) and the value — and, on the owner's linked
// binder, how many copies the collection no longer covers, with what that means. The public
// page passes a detail whose `missing_count`/`reserved_count` are null, so neither renders there.
const props = defineProps<{ binder: BinderDetail; readonly?: boolean }>()
const money = useCurrency()
const value = computed(() => money.formatUsd(props.binder.summary.value_usd))
// The pages that hold cards or gaps (the spread may offer one more, empty).
const pages = computed(() =>
  filledPageCount(usedPositions(props.binder), props.binder.rows, props.binder.cols),
)
const gaps = computed(() => props.binder.summary.reserved_count ?? 0)
const swatch = computed(() => {
  const color = normalizeBinderColor(props.binder.color)
  return { backgroundColor: color, color: binderInk(color) }
})
const missing = computed(() => props.binder.summary.missing_count ?? 0)
const count = computed(() => props.binder.summary.card_count)
</script>

<template>
  <div class="space-y-2">
    <div class="flex flex-wrap items-center gap-1.5 text-xs font-medium">
      <span
        class="inline-block size-4 rounded-full border shadow-sm"
        :style="swatch"
        aria-hidden="true"
      />
      <span
        v-if="!readonly"
        class="bg-muted text-muted-foreground inline-flex items-center gap-1 rounded-full px-2 py-0.5"
      >
        <component :is="binder.linked ? Link2 : Library" class="size-3" aria-hidden="true" />
        {{ binder.linked ? 'Linked to collection' : 'Standalone' }}
      </span>
      <span
        v-if="binder.is_public && !readonly"
        class="bg-info/15 text-info inline-flex items-center gap-1 rounded-full px-2 py-0.5"
      >
        <Globe class="size-3" aria-hidden="true" /> Public
      </span>
      <span class="bg-muted text-muted-foreground rounded-full px-2 py-0.5">
        {{ binder.rows }} × {{ binder.cols }} per page
      </span>
      <span
        v-if="binder.cover_slots > 0"
        class="bg-muted text-muted-foreground rounded-full px-2 py-0.5"
      >
        {{ binder.cover_slots }} cover pocket{{ binder.cover_slots === 1 ? '' : 's' }}
      </span>
    </div>
    <p class="text-muted-foreground text-sm tabular-nums">
      {{ count.toLocaleString() }} card{{ count === 1 ? '' : 's' }} · {{ pages }} page{{
        pages === 1 ? '' : 's'
      }}
      <template v-if="gaps > 0">
        · {{ gaps.toLocaleString() }} gap{{ gaps === 1 ? '' : 's' }}</template
      >
      <template v-if="value">
        · {{ value
        }}<span v-if="binder.summary.unpriced_count > 0" class="opacity-80">
          ({{ binder.summary.unpriced_count }} unpriced)</span
        >
      </template>
    </p>
    <p
      v-if="missing > 0"
      class="bg-warning/15 text-warning flex items-start gap-2 rounded-md px-3 py-2 text-sm"
    >
      <TriangleAlert class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
      <span>
        <strong>{{ missing }} card{{ missing === 1 ? '' : 's' }} not in your collection</strong> —
        your linked binders hold more copies than your collection does (a copy was removed from the
        collection after it went in a binder). They're marked on the pages.
      </span>
    </p>
  </div>
</template>
