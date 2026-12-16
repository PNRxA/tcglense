<script setup lang="ts">
import { computed, toRef } from 'vue'
import { RouterLink } from 'vue-router'
import { NotebookTabs } from '@lucide/vue'
import { useBindersContainingQuery } from '@/composables/binderQueries'
import type { CardBinderRef } from '@/lib/api'
import { normalizeBinderColor } from '@/lib/binderColor'
import { pagesLabel } from '@/lib/binderPages'
import { useAuthStore } from '@/stores/auth'

// The card page's "In your binders": which of the signed-in user's binders hold a copy of
// THIS printing (a binder pocket is a physical copy, so the match is exact), how many and in
// which finish, and on which page — each a link to the binder opened at that page. Renders
// nothing signed out, while loading, on an error, or when no binder holds it.
const props = defineProps<{ game: string; id: string }>()
const auth = useAuthStore()
const query = useBindersContainingQuery(toRef(props, 'game'), toRef(props, 'id'))
const refs = computed<CardBinderRef[]>(() => query.data.value?.data ?? [])

function pages(entry: CardBinderRef): number[] {
  return pagesLabel(entry.positions, entry.rows, entry.cols)
}
function link(entry: CardBinderRef): string {
  const first = pages(entry)[0] ?? 1
  const base = `/binders/${props.game}/${entry.binder_id}`
  return first > 1 ? `${base}?page=${first}` : base
}
function pagesText(entry: CardBinderRef): string {
  const list = pages(entry)
  return `${list.length === 1 ? 'page' : 'pages'} ${list.join(', ')}`
}
</script>

<template>
  <section v-if="auth.isAuthenticated && refs.length" aria-labelledby="card-binders-heading">
    <h3 id="card-binders-heading" class="mb-2 flex items-center gap-1.5 text-sm font-medium">
      <NotebookTabs class="text-muted-foreground size-4" aria-hidden="true" /> In your binders
    </h3>
    <ul class="flex flex-wrap gap-2">
      <li v-for="entry in refs" :key="entry.binder_id">
        <RouterLink
          :to="link(entry)"
          class="bg-card hover:border-primary/50 inline-flex max-w-full items-center gap-2 rounded-full border py-1 pr-3 pl-1.5 text-sm transition"
        >
          <span
            class="size-4 shrink-0 rounded-full border"
            :style="{ backgroundColor: normalizeBinderColor(entry.color) }"
            aria-hidden="true"
          />
          <span class="truncate font-medium" :title="entry.name">{{ entry.name }}</span>
          <span class="text-muted-foreground shrink-0 tabular-nums">
            <template v-if="entry.quantity">×{{ entry.quantity }}</template>
            <span v-if="entry.foil_quantity" class="text-foil">
              {{ entry.quantity ? ' + ' : '×' }}{{ entry.foil_quantity }} foil</span
            >
            · {{ pagesText(entry) }}
          </span>
        </RouterLink>
      </li>
    </ul>
  </section>
</template>
