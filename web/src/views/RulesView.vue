<script setup lang="ts">
import { computed, toRef } from 'vue'
import CardSearchBox from '@/components/cards/CardSearchBox.vue'
import LoadingRow from '@/components/cards/LoadingRow.vue'
import StickySearchBar from '@/components/cards/StickySearchBar.vue'
import PageBreadcrumbs from '@/components/PageBreadcrumbs.vue'
import RuleHitItem from '@/components/rules/RuleHitItem.vue'
import RulesAttribution from '@/components/rules/RulesAttribution.vue'
import RulesContents from '@/components/rules/RulesContents.vue'
import { useCardSearch } from '@/composables/useCardSearch'
import { useGameName } from '@/composables/useCatalog'
import { useRulesQuery } from '@/composables/useRules'
import { RULES_HUB_PATH, rulesPath } from '@/lib/rules'
import { usePageMeta } from '@/lib/seo'

// One game's Comprehensive Rules: the table of contents, and a search over every rule,
// subrule and glossary term. The search lives in `?q=` (debounced through the catalog
// views' own `useCardSearch`), so a search is shareable and Back returns to it. The rule
// pages under /rules/:game/:number are the deep-link targets; this is the hub that links
// them all.
const props = defineProps<{ game: string }>()
const game = toRef(props, 'game')

const { searchInput, query: committed } = useCardSearch()
const {
  query,
  missing,
  searching,
  hits,
  total,
  sections,
  source,
  effectiveDate,
  searchError,
  updating,
} = useRulesQuery(game, committed)

const gameName = useGameName(game)

const crumbs = computed(() => [
  { label: 'Home', to: '/' },
  { label: 'Rules', to: RULES_HUB_PATH },
  { label: gameName.value },
])

usePageMeta({
  title: () =>
    searching.value
      ? `“${committed.value}” — ${gameName.value} Comprehensive Rules`
      : `${gameName.value} Comprehensive Rules`,
  description: () =>
    `Browse and search the ${gameName.value} Comprehensive Rules — every section, rule and ` +
    'subrule plus the glossary, linked by number. Unofficial; the official document governs.',
  // A search is a view of this page, not a page of its own: every `?q=` collapses here.
  canonicalPath: () => (missing.value ? undefined : rulesPath(game.value)),
  // The SPA answers 200 for any game, so one with no rules says "don't index me" itself —
  // the soft-404 signal the rule and keyword pages give.
  noindex: () => missing.value,
})
</script>

<template>
  <div class="mx-auto max-w-5xl px-4 py-12">
    <PageBreadcrumbs :items="crumbs" />
    <header class="mb-6">
      <h1 class="text-3xl font-semibold tracking-tight">{{ gameName }} Comprehensive Rules</h1>
      <RulesAttribution
        v-if="source && effectiveDate"
        :source="source"
        :effective-date="effectiveDate"
        full
        class="mt-3"
      />
    </header>

    <StickySearchBar class="mb-6">
      <CardSearchBox
        v-model="searchInput"
        placeholder="Search the rules, e.g. layers or 702.19b"
        aria-label="Search the Comprehensive Rules"
        class="w-full max-w-xl"
      />
    </StickySearchBar>

    <LoadingRow v-if="query.isPending.value" label="Loading the rules…" />
    <p v-else-if="missing" class="text-muted-foreground py-12">
      No Comprehensive Rules for this game yet.
    </p>
    <p v-else-if="searchError" class="text-destructive py-6">{{ searchError }}</p>
    <p v-else-if="query.isError.value && !query.data.value" class="text-destructive py-12">
      Couldn't load the rules. Please retry.
    </p>

    <section v-else-if="searching" aria-labelledby="rules-results" :aria-busy="updating">
      <h2 id="rules-results" class="text-muted-foreground mb-3 text-sm" aria-live="polite">
        <template v-if="updating">Searching…</template>
        <template v-else-if="!total">No rules match “{{ committed }}”.</template>
        <template v-else-if="total > hits.length">
          Showing the best {{ hits.length }} of {{ total }} matches for “{{ committed }}”
        </template>
        <template v-else>
          {{ total }} {{ total === 1 ? 'match' : 'matches' }} for “{{ committed }}”
        </template>
      </h2>
      <ol class="max-w-3xl space-y-3" :class="updating ? 'opacity-60' : ''">
        <li v-for="hit in hits" :key="hit.number ?? `glossary:${hit.term}`">
          <RuleHitItem :hit="hit" :game="game" />
        </li>
      </ol>
    </section>

    <RulesContents v-else :sections="sections" :game="game" />
  </div>
</template>
