<script setup lang="ts">
import { computed, toRef, watch } from 'vue'
import { useRoute } from 'vue-router'
import BrowseHeader from '@/components/cards/BrowseHeader.vue'
import CardSearchBox from '@/components/cards/CardSearchBox.vue'
import LoadingRow from '@/components/cards/LoadingRow.vue'
import StickySearchBar from '@/components/cards/StickySearchBar.vue'
import PageBreadcrumbs from '@/components/PageBreadcrumbs.vue'
import KeywordIndexEntry from '@/components/keywords/KeywordIndexEntry.vue'
import KeywordKindTabs from '@/components/keywords/KeywordKindTabs.vue'
import KeywordLetterNav from '@/components/keywords/KeywordLetterNav.vue'
import { useGamesQuery, useUnknownGame } from '@/composables/useCatalog'
import { useKeywordIndex } from '@/composables/useKeywords'
import { keywordIndexPageMeta, pageMetaOptions } from '@/lib/pageMeta'
import { usePageMeta } from '@/lib/seo'

// One game's A-Z glossary index: every keyword ability, keyword action and ability word
// it defines, filterable by text and by kind. The per-keyword pages under
// /keywords/:game/:slug are the SERP landing targets; this is the hub that links them all
// and the page someone browses when they don't yet know what they're looking for.
const props = defineProps<{ game: string }>()
const game = toRef(props, 'game')

const { query, filter, kind, filtering, kindCounts, sections, letters, total } =
  useKeywordIndex(game)

const route = useRoute()

// The game's display name, from the same cached registry the nav and the other landings
// read — so the heading says "Magic: The Gathering", not "mtg". Falls back to the slug
// until the (tiny, long-cached) games list lands.
const gamesQuery = useGamesQuery()
const gameName = computed(
  () => gamesQuery.data.value?.data.find((row) => row.id === game.value)?.name ?? game.value,
)

const crumbs = computed(() => [
  { label: 'Home', to: '/' },
  { label: 'Keywords', to: '/keywords' },
  { label: gameName.value },
])

// lib/pageMeta.ts, which the API mirrors when it serves this URL's HTML. A game the registry
// doesn't have is a soft 404 (`noindex`, no canonical), matching the API's real 404.
const unknownGame = useUnknownGame(game)
usePageMeta(
  pageMetaOptions(() => keywordIndexPageMeta(game.value, gameName.value, unknownGame.value)),
)

// A deep link like /keywords/mtg#d should still land on that letter. The jump strip
// itself uses buttons (see KeywordLetterNav), so this only runs for an incoming hash,
// once the sections exist to scroll to.
watch(
  () => query.isSuccess.value,
  (loaded) => {
    if (!loaded || !route.hash) return
    requestAnimationFrame(() => {
      document.getElementById(route.hash.slice(1))?.scrollIntoView({ block: 'start' })
    })
  },
  { immediate: true },
)
</script>

<template>
  <div class="mx-auto max-w-page px-4 pt-6 pb-10">
    <PageBreadcrumbs :items="crumbs" />
    <!-- The count only appears once the glossary lands — a placeholder "0 keyword abilities" is
      worse than no number at all. -->
    <BrowseHeader :title="`${gameName} keywords`">
      <template v-if="total">
        {{ total }} keyword abilities, actions and ability words, explained.
      </template>
      <template v-else>Every keyword ability, action and ability word, explained.</template>
    </BrowseHeader>

    <StickySearchBar class="mb-3 flex flex-wrap items-center gap-3 sm:flex-nowrap">
      <CardSearchBox
        v-model="filter"
        placeholder="Filter keywords…"
        aria-label="Filter keywords by name or rules text"
        class="w-full sm:w-64"
      />
      <KeywordKindTabs class="sm:shrink-0" v-model="kind" :counts="kindCounts" />
    </StickySearchBar>

    <KeywordLetterNav v-if="!filtering" :letters="letters" class="mb-4" />

    <LoadingRow v-if="query.isPending.value" label="Loading keywords…" />
    <p v-else-if="query.isError.value" class="text-destructive py-12">
      Couldn't load the keyword glossary. Please retry.
    </p>
    <p v-else-if="!total" class="text-muted-foreground py-12">
      No keyword glossary for this game yet.
    </p>
    <p v-else-if="!sections.length" class="text-muted-foreground py-12">
      No keywords match “{{ filter }}”.
    </p>

    <div v-else class="space-y-8">
      <!-- `content-visibility` keeps the ~350-tile single page cheap to render; the
        scroll margin stops a jump landing under the sticky filter bar. -->
      <section
        v-for="section in sections"
        :id="section.id"
        :key="section.letter"
        class="scroll-mt-40 [content-visibility:auto] sm:scroll-mt-28"
      >
        <!-- The filter bar wraps to two rows below `sm` (the search box goes full-width),
          so the offset a letter heading has to clear is taller there. -->
        <div
          class="bg-background/85 top-safe-27 sticky z-10 -mx-4 mb-3 flex items-baseline gap-2 border-b px-4 py-2 backdrop-blur sm:top-safe-15"
        >
          <h2 class="text-lg font-semibold">{{ section.letter }}</h2>
          <span class="text-muted-foreground text-xs tabular-nums">{{ section.group.length }}</span>
        </div>
        <ul class="grid gap-3 sm:grid-cols-2 xl:grid-cols-3 2xl:grid-cols-4">
          <li v-for="entry in section.group" :key="entry.slug">
            <KeywordIndexEntry :game="game" :entry="entry" />
          </li>
        </ul>
      </section>
    </div>
  </div>
</template>
