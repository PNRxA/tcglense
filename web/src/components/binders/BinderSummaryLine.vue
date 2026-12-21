<script setup lang="ts">
import { computed } from 'vue'
import { Globe, Library, Link2, TriangleAlert } from '@lucide/vue'
import { useCurrency } from '@/composables/useCurrency'
import type { BinderDetail } from '@/lib/api'
import { binderInk, normalizeBinderColor } from '@/lib/binderColor'
import { filledPageCount, usedPositions } from '@/lib/binderPages'

// A binder page's header facts: the colour swatch and kind/public chips, then the counts and
// the value of the cards in it, then the gaps (an import's or reserved by hand; owner only) with
// what they're worth — kept after the binder's own value so it never reads as part of it — and,
// on the owner's linked binder, how many copies the collection no longer covers, with what that
// means. The public page passes a detail whose `missing_count`/`reserved_count`/
// `reserved_value_usd` are null, so none of them renders there.
const props = defineProps<{ binder: BinderDetail; readonly?: boolean }>()
const money = useCurrency()
const value = computed(() => money.formatUsd(props.binder.summary.value_usd))
// The pages that hold cards or gaps (the spread may offer one more, empty).
const pages = computed(() =>
  filledPageCount(usedPositions(props.binder), props.binder.rows, props.binder.cols),
)
const gaps = computed(() => props.binder.summary.reserved_count ?? 0)
// What the gaps are worth (each at its cheapest finish); null when none is priced.
const gapValue = computed(() => money.formatUsd(props.binder.summary.reserved_value_usd))
const gapsUnpriced = computed(() => props.binder.summary.reserved_unpriced_count ?? 0)
const swatch = computed(() => {
  const color = normalizeBinderColor(props.binder.color)
  return { backgroundColor: color, color: binderInk(color) }
})
const missing = computed(() => props.binder.summary.missing_count ?? 0)
const count = computed(() => props.binder.summary.card_count)
const plural = (n: number, noun: string) => `${n.toLocaleString()} ${noun}${n === 1 ? '' : 's'}`
// The facts line, one inline-block run per fact: a run moves to the next line whole ("179 gaps
// worth $1,053.88 (2 unpriced)" stays together), so a narrow line wraps only between facts, and
// only a run wider than the whole line wraps inside. The " ·" separator ends the run before it
// (after a no-break space), so a dot never starts a line; the plain space between runs is the
// break opportunity (an interpolation, as the template compiler drops a whitespace-only text).
const facts = computed(() => {
  const list: { text: string; unpriced?: number }[] = [
    { text: plural(count.value, 'card') },
    { text: plural(pages.value, 'page') },
  ]
  if (value.value) {
    list.push({ text: value.value, unpriced: props.binder.summary.unpriced_count })
  }
  if (gaps.value > 0) {
    const gapText = plural(gaps.value, 'gap')
    list.push(
      gapValue.value
        ? {
            text: `${gapText} worth ${gapValue.value}`,
            unpriced: gapsUnpriced.value,
          }
        : { text: gapText },
    )
  }
  return list
})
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
      <template v-for="(fact, i) in facts" :key="i"
        ><template v-if="i > 0">{{ ' ' }}</template
        ><span class="inline-block"
          >{{ fact.text
          }}<span v-if="fact.unpriced" class="opacity-80"> ({{ fact.unpriced }} unpriced)</span
          ><template v-if="i < facts.length - 1">&nbsp;·</template></span
        ></template
      >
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
