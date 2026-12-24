<script setup lang="ts">
import { computed, ref, toRef } from 'vue'
import { ArrowUpDown, Tags } from '@lucide/vue'
import { RouterLink, useRoute } from 'vue-router'
import CardPagination from '@/components/cards/CardPagination.vue'
import CardSearchBox from '@/components/cards/CardSearchBox.vue'
import LoadingRow from '@/components/cards/LoadingRow.vue'
import RadioSelectMenu from '@/components/cards/RadioSelectMenu.vue'
import StatsEmptyState from '@/components/stats/StatsEmptyState.vue'
import StatsSubpageHeader from '@/components/stats/StatsSubpageHeader.vue'
import StatsUnknownGame from '@/components/stats/StatsUnknownGame.vue'
import { Button } from '@/components/ui/button'
import { useStatsSubpage } from '@/composables/useStatsSubpage'
import { useTagBrowse } from '@/composables/useTagBrowse'
import { isNotFound } from '@/lib/pageMeta'
import { statsPage } from '@/lib/statsPages'
import {
  TAG_BROWSE_BLURB,
  TAG_BROWSE_KINDS,
  TAG_BROWSE_PAGE_SIZE,
  TAG_BROWSE_SORTS,
  countLabel,
  tagBrowseLabel,
  tagBrowsePagePath,
  tagBrowseTitle,
  tagKindFor,
  totalLabel,
  type TagBrowseKind,
} from '@/lib/tagBrowse'
import { TAG_KIND_COPY } from '@/lib/tagKinds'
import { tagSearchLocation } from '@/lib/universalSearch'

// The tag browser: one Tagger vocabulary (function or art — two routes, one view) searched,
// sorted and paged server-side, each tag linking to the card search for it. The search, sort
// and page ride the URL (`useTagBrowse`), so a view is shareable and Back-safe, and the kind
// switch is a real link between the two URLs (keeping the search and sort, restarting paging).
const props = defineProps<{ game: string; kind: TagBrowseKind }>()
const game = toRef(props, 'game')
const kind = toRef(props, 'kind')
const route = useRoute()

const { searchInput, q, page, sort, read } = useTagBrowse(game, kind)
const notFound = computed(() => isNotFound(read.error.value))
const {
  page: header,
  gameName,
  unknownGame,
} = useStatsSubpage(
  game,
  () => ({
    ...statsPage('tags'),
    title: tagBrowseTitle(kind.value),
    description: TAG_BROWSE_BLURB[kind.value],
    to: (g: string) => tagBrowsePagePath(g, kind.value),
  }),
  notFound,
)

const copy = computed(() => TAG_KIND_COPY[tagKindFor(kind.value)])
const result = computed(() => read.data.value)
const total = computed(() => result.value?.total ?? 0)
const sortLabel = computed(
  () => TAG_BROWSE_SORTS.find((s) => s.value === sort.value)?.label ?? TAG_BROWSE_SORTS[0].label,
)
const resultsTop = ref<HTMLElement | null>(null)

/** The other kind's URL, keeping the search and sort (paging restarts). */
function kindLink(target: TagBrowseKind) {
  const query = { ...route.query }
  delete query.page
  return { path: tagBrowsePagePath(game.value, target), query }
}
</script>

<template>
  <div class="mx-auto max-w-page px-4 pt-6 pb-10">
    <StatsSubpageHeader :game="game" :game-name="gameName" :page="header">
      <template #actions>
        <nav class="inline-flex rounded-lg border p-0.5" aria-label="Tag vocabulary">
          <RouterLink
            v-for="target in TAG_BROWSE_KINDS"
            :key="target"
            :to="kindLink(target)"
            class="rounded-md px-3 py-1 text-sm transition"
            :class="
              target === kind
                ? 'bg-primary text-primary-foreground'
                : 'text-muted-foreground hover:text-foreground'
            "
            :aria-current="target === kind ? 'page' : undefined"
          >
            {{ tagBrowseLabel(target) }}
          </RouterLink>
        </nav>
      </template>
    </StatsSubpageHeader>

    <StatsUnknownGame v-if="unknownGame" :game="game" />
    <template v-else>
      <div ref="resultsTop" class="mb-4 flex scroll-mt-20 flex-wrap items-center gap-3">
        <CardSearchBox
          v-model="searchInput"
          class="min-w-0 flex-1 basis-56 sm:max-w-md"
          :placeholder="`Search ${copy.noun}s, ${copy.placeholder}`"
          :aria-label="`Search ${copy.noun}s`"
        />
        <RadioSelectMenu
          v-model="sort"
          :options="TAG_BROWSE_SORTS"
          label="Sort"
          :trigger-icon="ArrowUpDown"
          :trigger-label="sortLabel"
          content-class="w-40"
        />
      </div>

      <!-- An empty page held over from the previous search (placeholder data) says nothing about
        this one: keep loading rather than claim no match, or that nothing was ever imported. -->
      <LoadingRow
        v-if="read.isPending.value || (!total && read.isPlaceholderData.value)"
        :label="`Loading ${copy.noun}s…`"
      />
      <p v-else-if="read.isError.value || !result" class="text-destructive py-12">
        Couldn't load the {{ copy.noun }}s. Please retry.
      </p>
      <StatsEmptyState
        v-else-if="!total && !q"
        :icon="Tags"
        :title="`${copy.label} haven't been imported on this server yet.`"
        data-test="tags-not-imported"
      >
        They come from the community-maintained Scryfall Tagger; until they're imported there's
        nothing to list.
      </StatsEmptyState>
      <StatsEmptyState
        v-else-if="!total"
        :title="`No ${copy.noun}s match “${q}”.`"
        data-test="tags-no-match"
      >
        <template #action>
          <Button variant="outline" size="sm" @click="searchInput = ''">Clear the search</Button>
        </template>
      </StatsEmptyState>
      <template v-else>
        <p class="text-muted-foreground mb-2 text-sm" data-test="tags-total">
          {{ totalLabel(kind, total) }}<template v-if="q"> matching “{{ q }}”</template>
        </p>
        <!-- Every cell draws its own right and bottom rule, pulled under the frame at the edges,
          so a part-filled last row still reads as one table. -->
        <ul
          class="bg-card grid overflow-hidden rounded-xl border shadow-sm transition-opacity md:grid-cols-2 2xl:grid-cols-3"
          :class="read.isPlaceholderData.value ? 'opacity-60' : ''"
          :aria-busy="read.isPlaceholderData.value"
        >
          <li
            v-for="tag in result.data"
            :key="tag.slug"
            :data-tag="tag.slug"
            class="-mr-px -mb-px min-w-0 border-r border-b"
          >
            <RouterLink
              :to="tagSearchLocation(game, tagKindFor(kind), tag.slug)"
              class="group hover:bg-muted/50 flex h-full items-center gap-4 px-4 py-2.5 -outline-offset-2"
            >
              <span class="min-w-0 flex-1">
                <span class="block truncate text-sm font-medium group-hover:underline">
                  {{ tag.label }}
                </span>
                <span
                  v-if="tag.description"
                  class="text-muted-foreground line-clamp-2 text-xs"
                  :title="tag.description"
                >
                  {{ tag.description }}
                </span>
              </span>
              <span class="text-muted-foreground shrink-0 text-right text-xs tabular-nums">
                {{ countLabel(kind, tag.count) }}
              </span>
            </RouterLink>
          </li>
        </ul>
        <CardPagination
          v-model:page="page"
          class="mt-4"
          :page-size="TAG_BROWSE_PAGE_SIZE"
          :total="total"
          :loading="read.isPlaceholderData.value"
          :scroll-target="resultsTop"
        />
      </template>
    </template>
  </div>
</template>
