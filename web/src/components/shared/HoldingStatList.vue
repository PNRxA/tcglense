<script setup lang="ts">
import { computed } from 'vue'
import StatChangeLine from '@/components/shared/StatChangeLine.vue'
import type { StatChange } from '@/lib/valueChange'
import type { MoverWindow } from '@/lib/api'

// A flex-wrapping row of summary stats (a `<dl>` of label → value pairs) shared by the
// collection and wish-list landings: the top-of-page combined overview and the per-section
// (cards / sealed) breakdowns all render through here so every stat block formats
// identically. An item whose value is `null`/`undefined` is dropped, so a caller can pass an
// unpriced money value straight through and have just that stat self-hide (matching the old
// per-`<dl>` `v-if` gates); pass an empty `items` array and the whole list renders nothing.
// `size="lg"` bumps the value type scale for the combined overview so it reads as the
// headline above the smaller per-section rows; `size="sm"` sits under a headline figure of its
// own (HoldingOverview). A money stat may carry a `change` — its
// movement over a window — rendered as a one-line delta beneath the value (the collection's
// totals do; the wish list, a shopping list, never does). Bind `v-model:change-window` to
// make every change line's window tag a picker for that shared window; unbound, the tags are
// plain text. A caller can put a control beside a stat's label through the
// `#label-action="{ item }"` scoped slot (rendered inside the `<dt>`, after the text — the
// collection landing's bulk-threshold cog); give the item a stable `key` to pick it out rather
// than matching on the display label. The slot is per item: render nothing for the rest.
export interface StatItem {
  /** A stable identity for the stat (the `v-for` key, and what a `label-action` slot matches
   * on); defaults to the label. */
  key?: string
  label: string
  value: string | null | undefined
  /** The stat's movement (see `describeValueChange`); absent/null shows the value alone. */
  change?: StatChange | null
  /** The movement is still loading: hold its line, so its arrival moves nothing below. */
  changePending?: boolean
}

const props = withDefaults(
  defineProps<{
    items: StatItem[]
    size?: 'sm' | 'md' | 'lg'
  }>(),
  { size: 'md' },
)
// The shared window the change lines' tags pick; `undefined` when the caller has no window
// state to offer (the tags then render as text).
const changeWindow = defineModel<MoverWindow>('changeWindow')

defineSlots<{
  /** An optional control beside one stat's label (e.g. a settings cog); keep it inline-sized
   * so the label row doesn't grow. */
  'label-action'?: (props: { item: StatItem }) => unknown
}>()

const shown = computed(() => props.items.filter((item) => item.value != null))
</script>

<template>
  <dl v-if="shown.length" class="flex flex-wrap gap-x-8 gap-y-3">
    <div v-for="item in shown" :key="item.key ?? item.label">
      <dt class="text-muted-foreground flex items-center gap-1 text-xs tracking-wide uppercase">
        <span>{{ item.label }}</span>
        <slot name="label-action" :item="item" />
      </dt>
      <!-- The movement lives inside the <dd>: it is part of the value's definition (and a
           <dl> wrapper <div> may hold nothing but <dt>/<dd> children). -->
      <dd
        class="font-semibold tabular-nums"
        :class="{ sm: 'text-base', md: 'text-xl', lg: 'text-2xl' }[size]"
      >
        <span>{{ item.value }}</span>
        <StatChangeLine
          v-if="item.change"
          :change="item.change"
          :pickable="changeWindow !== undefined"
          @pick="changeWindow = $event"
        />
        <div v-else-if="item.changePending" class="mt-0.5 h-5" aria-hidden="true" />
      </dd>
    </div>
  </dl>
</template>
