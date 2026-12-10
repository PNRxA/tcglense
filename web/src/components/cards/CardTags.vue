<script setup lang="ts">
import { computed, ref, toRef, watch } from 'vue'
import { RouterLink } from 'vue-router'
import { ChevronDown, ChevronUp } from '@lucide/vue'
import { useCardTags } from '@/composables/useTags'
import type { TagKind } from '@/lib/api'
import { addTag } from '@/lib/searchBuilder'
import { TAG_KIND_COPY } from '@/lib/tagKinds'

// A card page tag panel for one Tagger vocabulary: "Artwork tags" (`kind: 'art'`, what
// the card's painting depicts — issue #140) or "Function tags" (`kind: 'oracle'`, what
// the card does — issue #760). Art tags key on the artwork and function tags on the
// card's gameplay identity, so either way every printing sharing that key shows the same
// list; clicking a tag runs the `art:` / `otag:` search it corresponds to.
//
// The list is hierarchy-expanded server-side (an artwork tagged `squirrel` also
// carries `rodent`, `animal`, …) and ordered rarest-first, so the specific, descriptive
// tags come first and the broad ancestors trail — which is why showing only the first
// few and hiding the rest behind "Show more" loses nothing interesting. Renders nothing
// when the card carries no tags of the kind.
const props = defineProps<{ game: string; id: string; kind: TagKind }>()
const game = toRef(props, 'game')
const id = toRef(props, 'id')
const copy = computed(() => TAG_KIND_COPY[props.kind])

/** How many tags show before the "Show more" cut. Enough to cover a typical card's
 * descriptive tags; the tail is the broad ancestry (`creature`, `object`, …). */
const VISIBLE_TAGS = 10

// `kind` is fixed for an instance's life (the card page mounts one panel per vocabulary).
const query = useCardTags(props.kind, game, id)
const tags = computed(() => query.data.value?.data ?? [])

// Collapsed by default, and re-collapsed when the id changes — the component is reused
// across card-to-card navigation (and inside the long-lived detail modal), so an
// expansion must not leak from one card to the next, same as CardLegalities.
const showAll = ref(false)
watch(id, () => {
  showAll.value = false
})

const visible = computed(() => (showAll.value ? tags.value : tags.value.slice(0, VISIBLE_TAGS)))
const hiddenCount = computed(() => Math.max(0, tags.value.length - VISIBLE_TAGS))

/** The card-browse search for one tag — the same `art:` / `otag:` token the
 * advanced-search panel writes, built through the shared query builder so the key and
 * quoting stay in one place. */
const searchFor = (slug: string) => ({
  path: `/cards/${game.value}/cards`,
  query: { q: addTag('', props.kind, slug) },
})
</script>

<template>
  <div v-if="tags.length" class="bg-card rounded-xl border p-4 shadow-sm">
    <h2 class="text-sm font-semibold">{{ copy.panelTitle }}</h2>
    <p class="text-muted-foreground mt-0.5 mb-3 text-xs">{{ copy.panelDescription }}</p>
    <div class="flex flex-wrap gap-1.5">
      <RouterLink
        v-for="tag in visible"
        :key="tag.slug"
        :to="searchFor(tag.slug)"
        class="hover:bg-accent hover:text-accent-foreground inline-flex h-7 items-center gap-1.5 rounded-md border px-2 text-xs transition-colors"
        :title="tag.description ?? undefined"
      >
        <span>{{ tag.label }}</span>
        <!-- The count is *artworks* (art) or *cards* (function), while the link runs a
          card search — which returns printings, so the two numbers legitimately differ
          (one painting or one card, many reprints). Spelled out here rather than left as a
          bare number the reader would read as a result count. -->
        <span
          class="text-muted-foreground tabular-nums"
          :title="`${tag.count.toLocaleString()} ${copy.countUnit} tagged ${tag.label}`"
        >
          {{ tag.count.toLocaleString() }}
        </span>
      </RouterLink>
    </div>
    <button
      v-if="hiddenCount"
      type="button"
      class="text-muted-foreground hover:text-foreground mt-3 inline-flex items-center gap-1 text-xs font-medium"
      :aria-expanded="showAll"
      @click="showAll = !showAll"
    >
      <component :is="showAll ? ChevronUp : ChevronDown" class="size-3.5" aria-hidden="true" />
      {{ showAll ? 'Show fewer tags' : `Show all tags (${hiddenCount} more)` }}
    </button>
  </div>
</template>
