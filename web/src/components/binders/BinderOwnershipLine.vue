<script setup lang="ts">
import { computed } from 'vue'
import { RouterLink, useRoute } from 'vue-router'
import { CircleCheck } from '@lucide/vue'
import type { BinderOwnershipSummary } from '@/lib/binderOwnership'

// The signed-in visitor's line under a public binder's summary: how many of its cards are in
// their own collection and on which pages — each a `?page=` link (replace, like the spread's
// own page turns) that the spread follows (`useBinderPages`) — or, with none, a quiet line.
// The caller renders it only once the counts are ready.
const props = defineProps<{
  summary: BinderOwnershipSummary
  /** The binder holds cards on more than one page (else the page list is noise). */
  multiPage: boolean
}>()
const route = useRoute()

const pages = computed(() => (props.multiPage ? props.summary.pages : []))
function pageLink(page: number) {
  return { query: { ...route.query, page: page === 0 ? undefined : String(page + 1) } }
}
</script>

<template>
  <p v-if="summary.total > 0 && summary.matched === 0" class="text-muted-foreground text-sm">
    None of these cards are in your collection.
  </p>
  <p
    v-else-if="summary.matched > 0"
    class="flex flex-wrap items-center gap-x-1.5 gap-y-1 text-sm"
    data-testid="binder-ownership"
  >
    <CircleCheck class="text-success size-4 shrink-0" aria-hidden="true" />
    <span>
      You own <strong class="tabular-nums">{{ summary.matched.toLocaleString() }}</strong> of the
      {{ summary.total.toLocaleString() }} card{{ summary.total === 1 ? '' : 's' }} in this
      binder<template v-if="pages.length">
        — on {{ pages.length === 1 ? 'page' : 'pages' }}</template
      ><template v-else>.</template>
    </span>
    <span v-for="(page, i) in pages" :key="page" class="tabular-nums">
      <RouterLink
        :to="pageLink(page)"
        replace
        class="text-primary underline"
        :aria-label="`Turn to page ${page + 1}`"
        >{{ page + 1 }}</RouterLink
      ><span v-if="i < pages.length - 1" aria-hidden="true">,</span>
    </span>
  </p>
</template>
