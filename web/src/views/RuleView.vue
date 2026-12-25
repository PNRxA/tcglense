<script setup lang="ts">
import { computed, nextTick, toRef, watch, watchEffect } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { ArrowLeft, ArrowRight, ArrowUp, SearchX } from '@lucide/vue'
import LoadingRow from '@/components/cards/LoadingRow.vue'
import PageBreadcrumbs from '@/components/PageBreadcrumbs.vue'
import RuleEntryBlock from '@/components/rules/RuleEntryBlock.vue'
import RuleExamples from '@/components/rules/RuleExamples.vue'
import RulesAttribution from '@/components/rules/RulesAttribution.vue'
import RuleText from '@/components/rules/RuleText.vue'
import { Button } from '@/components/ui/button'
import { useGameName } from '@/composables/useCatalog'
import { useRuleLookup } from '@/composables/useRules'
import { RULE_KIND_LABELS, ruleCrumbs, ruleLabel, rulePath, rulesPath } from '@/lib/rules'
import { pageMetaOptions, rulePageMeta } from '@/lib/pageMeta'
import { usePageMeta } from '@/lib/seo'

// One Comprehensive Rules entry — a section, a rule, a subrule or a lettered subrule — with
// the headings it sits under, its subrules in document order and the way on to its
// neighbours. The deep-link target for "rule 702.19b": a lettered subrule shows itself with
// its ancestors as context and a link up to its parent.
const props = defineProps<{ game: string; number: string }>()
const game = toRef(props, 'game')
const number = toRef(props, 'number')

const router = useRouter()
const route = useRoute()
const { query, lookup, notFound, rule, children } = useRuleLookup(game, number)
const gameName = useGameName(game)

// A non-canonical spelling the API still resolved (`/rules/mtg/702.19B`, a trailing dot) is
// replaced with the canonical URL, so one rule never renders at two addresses. The hash (and
// any query) rides along, so `/rules/mtg/702.19B#702.19b` still lands on its anchor.
watchEffect(() => {
  const found = rule.value
  if (found && found.number !== props.number) {
    router.replace({
      path: rulePath(props.game, found.number),
      query: route.query,
      hash: route.hash,
    })
  }
})

// A deep link to a child (`/rules/mtg/702.19#702.19b`) lands on it once the list exists — the
// router's own hash scroll runs before the lookup answers. vue-router already decodes
// `route.hash`, so it is used as given: decoding again would throw on a literal `%`.
watch(
  () => query.isSuccess.value,
  async (loaded) => {
    if (!loaded || !route.hash) return
    await nextTick()
    document.getElementById(route.hash.slice(1))?.scrollIntoView()
  },
  { immediate: true },
)

const parent = computed(() => {
  const ancestors = lookup.value?.ancestors ?? []
  return ancestors[ancestors.length - 1]
})
const crumbs = computed(() =>
  lookup.value && rule.value ? ruleCrumbs(game.value, lookup.value.ancestors, rule.value) : [],
)
const childrenHeading = computed(() =>
  rule.value?.kind === 'section' ? 'Rules in this section' : 'Subrules',
)

// Title, the rule-text-led description, canonical and the breadcrumb JSON-LD — lib/pageMeta.ts,
// which the API mirrors when it serves this URL's HTML. An unknown number is `noindex` — the
// soft-404 signal the keyword pages give (the API answers it a real 404).
const meta = computed(() => rulePageMeta(game.value, lookup.value, notFound.value))
usePageMeta(pageMetaOptions(() => meta.value))
</script>

<template>
  <div class="mx-auto max-w-page px-4 pt-6 pb-10">
    <div v-if="notFound" class="py-16 text-center">
      <SearchX class="text-muted-foreground mx-auto size-10" />
      <h1 class="mt-4 text-2xl font-semibold tracking-tight">Rule not found</h1>
      <p class="text-muted-foreground mt-2">
        The {{ gameName }} Comprehensive Rules have no rule “{{ number }}”.
      </p>
      <Button variant="outline" class="mt-6" as-child>
        <RouterLink :to="rulesPath(game)">Browse the rules</RouterLink>
      </Button>
    </div>

    <LoadingRow v-else-if="query.isPending.value" label="Loading the rule…" />
    <p v-else-if="query.isError.value" class="text-destructive py-12">
      Couldn't load this rule. Please retry.
    </p>

    <!-- xl and up: the way on (previous, contents, next) and the attribution sit beside the text
      and stay in view; below that they close the page. -->
    <article
      v-else-if="lookup && rule"
      class="xl:grid xl:grid-cols-[minmax(0,1fr)_17rem] xl:items-start xl:gap-x-10"
    >
      <PageBreadcrumbs :items="crumbs" class="xl:col-span-2" />

      <div class="min-w-0">
        <header>
          <p class="text-muted-foreground text-sm">{{ gameName }} Comprehensive Rules</p>
          <h1
            v-if="rule.heading"
            class="mt-1 text-2xl font-semibold tracking-tight text-balance sm:text-3xl"
          >
            <span class="text-muted-foreground mr-2 font-mono tabular-nums">{{ rule.number }}</span>
            <RuleText :text="rule.text" :game="game" />
          </h1>
          <h1 v-else class="mt-1 text-2xl font-semibold tracking-tight sm:text-3xl">
            {{ RULE_KIND_LABELS[rule.kind] }}
            <span class="font-mono tabular-nums">{{ rule.number }}</span>
          </h1>
          <RouterLink
            v-if="parent && !rule.heading"
            :to="rulePath(game, parent.number)"
            class="text-muted-foreground hover:text-foreground mt-2 inline-flex items-start gap-1.5 text-sm transition-colors"
          >
            <ArrowUp class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
            <span>Part of {{ ruleLabel(parent, 64) }}</span>
          </RouterLink>
        </header>

        <!-- The rule itself, above the fold — a heading's title is already the h1. -->
        <div
          v-if="!rule.heading || rule.examples.length"
          class="bg-card mt-5 max-w-4xl rounded-xl border p-5"
        >
          <p
            v-if="!rule.heading"
            class="leading-relaxed sm:text-lg text-pretty whitespace-pre-line"
          >
            <RuleText :text="rule.text" :game="game" />
          </p>
          <RuleExamples :examples="rule.examples" :game="game" />
        </div>

        <section v-if="children.length" class="mt-6" aria-labelledby="rule-children">
          <h2 id="rule-children" class="mb-3 text-lg font-semibold">{{ childrenHeading }}</h2>
          <p v-if="lookup.descendants_omitted" class="text-muted-foreground mb-4 text-sm">
            Each of these opens to read its own subrules.
          </p>
          <ol
            :class="lookup.descendants_omitted ? 'columns-[22rem] gap-x-10' : 'max-w-4xl space-y-4'"
          >
            <li
              v-for="child in children"
              :key="child.entry.number"
              :class="[
                child.depth > 0 ? 'border-l pl-4 sm:ml-4' : '',
                lookup.descendants_omitted ? 'mb-2 break-inside-avoid' : '',
              ]"
            >
              <RuleEntryBlock
                :entry="child.entry"
                :game="game"
                :expandable="lookup.descendants_omitted"
              />
            </li>
          </ol>
        </section>
      </div>

      <div class="xl:bg-card xl:sticky xl:top-safe-4 xl:rounded-xl xl:border xl:p-4">
        <nav
          aria-label="Previous and next rule"
          class="mt-10 flex items-center justify-between gap-4 border-t pt-6 text-sm xl:mt-0 xl:grid xl:grid-cols-2 xl:gap-x-3 xl:gap-y-2 xl:border-t-0 xl:pt-0"
        >
          <RouterLink
            v-if="lookup.previous"
            :to="rulePath(game, lookup.previous)"
            class="text-muted-foreground hover:text-foreground inline-flex items-center gap-1.5 font-mono tabular-nums transition-colors"
          >
            <ArrowLeft class="size-4" aria-hidden="true" />
            <span class="sr-only">Previous: rule</span> {{ lookup.previous }}
          </RouterLink>
          <span v-else />
          <RouterLink :to="rulesPath(game)" class="hover:underline xl:order-last xl:col-span-2"
            >Contents</RouterLink
          >
          <RouterLink
            v-if="lookup.next"
            :to="rulePath(game, lookup.next)"
            class="text-muted-foreground hover:text-foreground inline-flex items-center gap-1.5 font-mono tabular-nums transition-colors xl:justify-self-end"
          >
            <span class="sr-only">Next: rule</span> {{ lookup.next }}
            <ArrowRight class="size-4" aria-hidden="true" />
          </RouterLink>
          <span v-else />
        </nav>

        <RulesAttribution
          :source="lookup.source"
          :effective-date="lookup.effective_date"
          class="mt-6 xl:mt-4 xl:border-t xl:pt-4"
        />
      </div>
    </article>
  </div>
</template>
