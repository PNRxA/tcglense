<script setup lang="ts">
import { computed, toRef, watchEffect } from 'vue'
import { useRouter } from 'vue-router'
import { useQuery } from '@tanstack/vue-query'
import { ArrowLeft, ArrowRight, Scale, SearchX } from '@lucide/vue'
import CardGrid from '@/components/cards/CardGrid.vue'
import CardGridSkeleton from '@/components/cards/CardGridSkeleton.vue'
import LoadingRow from '@/components/cards/LoadingRow.vue'
import ManaSymbols from '@/components/cards/ManaSymbols.vue'
import PageBreadcrumbs from '@/components/PageBreadcrumbs.vue'
import KeywordKindChip from '@/components/keywords/KeywordKindChip.vue'
import { Button } from '@/components/ui/button'
import { useGamesQuery } from '@/composables/useCatalog'
import { useKeywordEntry } from '@/composables/useKeywords'
import { previewCards } from '@/lib/api'
import { ZONE_CARD_SIZE_GRID_CLASS } from '@/lib/cardSize'
import { KIND_BLURBS, glossaryPath, keywordPath } from '@/lib/keywords'
import { PRICED_CATALOG_STALE_MS } from '@/lib/queryClient'
import { rulePath } from '@/lib/rules'
import { keywordPageMeta, pageMetaOptions } from '@/lib/pageMeta'
import { usePageMeta } from '@/lib/seo'
import { keywordCrumbs } from '@/lib/structuredData'

// One keyword's page — the landing target for a search like "tcglense vigilance". The
// answer sits above the fold, then the page turns the visitor into a catalog visit:
// cards that actually use the keyword, priced, and the search that finds the rest.
const props = defineProps<{ game: string; slug: string }>()
const game = toRef(props, 'game')
const slug = toRef(props, 'slug')

const router = useRouter()
const { query, entry, notFound, previous, next, related } = useKeywordEntry(game, slug)

// A non-canonical spelling that still resolved (`/keywords/First-Strike`) is replaced
// with the canonical URL, so one page never renders at two addresses.
watchEffect(() => {
  const found = entry.value
  if (found && found.slug !== props.slug) router.replace(keywordPath(props.game, found.slug))
})

const gamesQuery = useGamesQuery()
const gameName = computed(
  () => gamesQuery.data.value?.data.find((row) => row.id === game.value)?.name ?? game.value,
)

const crumbs = computed(() => (entry.value ? keywordCrumbs(game.value, entry.value.name) : []))

/** A few cards that carry the keyword, priciest first — the `kw:` search filter is
 * exactly what this page wants, and it's the same query the "browse all" button below
 * hands to the catalog. Read through the count-free preview rather than the paged
 * listing: a page's `total` is a second full scan of the catalog, and this panel only
 * ever showed the number in a button label. */
const cardsQuery = useQuery({
  queryKey: ['keyword-cards', game, computed(() => entry.value?.name)],
  queryFn: ({ signal }) =>
    previewCards(
      game.value,
      { q: `kw:"${entry.value?.name}"`, limit: 8, sort: 'price', dir: 'desc' },
      signal,
    ),
  enabled: computed(() => !!entry.value),
  staleTime: PRICED_CATALOG_STALE_MS,
})

const exampleCards = computed(() => cardsQuery.data.value?.data ?? [])
const browseAll = computed(() => ({
  path: `/cards/${game.value}/cards`,
  query: { q: `kw:"${entry.value?.name}"` },
}))

// Title, the definition-led description, canonical and the `DefinedTerm` + breadcrumb JSON-LD —
// lib/pageMeta.ts, which the API mirrors when it serves this URL's HTML. The definition leads
// the description so the snippet answers "what does vigilance do" itself. An unknown slug is
// `noindex` with no canonical — the soft-404 signal (the API answers it a real 404).
const meta = computed(() =>
  keywordPageMeta(game.value, gameName.value, entry.value, notFound.value),
)
usePageMeta(pageMetaOptions(() => meta.value))
</script>

<template>
  <div class="mx-auto max-w-page px-4 pt-6 pb-10">
    <div v-if="notFound" class="py-16 text-center">
      <SearchX class="text-muted-foreground mx-auto size-10" />
      <h1 class="mt-4 text-2xl font-semibold tracking-tight">Keyword not found</h1>
      <p class="text-muted-foreground mt-2">No glossary entry matches “{{ slug }}”.</p>
      <Button variant="outline" class="mt-6" as-child>
        <RouterLink :to="glossaryPath(game)">Browse all keywords</RouterLink>
      </Button>
    </div>

    <LoadingRow v-else-if="query.isPending.value" label="Loading keyword…" />

    <template v-else-if="entry">
      <PageBreadcrumbs :items="crumbs" />

      <!-- xl and up: the related keywords and the A–Z neighbours sit beside the answer and its
        cards; below that they follow them. -->
      <div class="xl:grid xl:grid-cols-[minmax(0,1fr)_17rem] xl:items-start xl:gap-x-10">
        <div class="@container min-w-0">
          <header>
            <KeywordKindChip :kind="entry.kind" />
            <h1 class="mt-2 text-2xl font-semibold tracking-tight sm:text-3xl">{{ entry.name }}</h1>
            <p class="text-muted-foreground mt-1 text-sm">{{ KIND_BLURBS[entry.kind] }}</p>
          </header>

          <!-- The answer, above the fold — this is what the search visitor came for. -->
          <div class="bg-card mt-5 max-w-4xl rounded-xl border p-5 shadow-sm">
            <p class="text-lg leading-relaxed whitespace-pre-line">
              <ManaSymbols :text="entry.text" />
            </p>
            <p v-if="entry.parameterized" class="text-muted-foreground mt-3 text-xs">
              Always printed with a value after it — a cost, a number, or a quality.
            </p>
            <!-- The rule that defines it, when the API matched one (`KeywordEntry.rule`) — the
          full text, examples and subrules live on the rules page. -->
            <p
              v-if="entry.rule"
              class="text-muted-foreground mt-4 flex flex-wrap items-center gap-x-1.5 text-sm"
            >
              <RouterLink
                :to="rulePath(game, entry.rule)"
                class="text-primary inline-flex items-center gap-1.5 font-medium underline-offset-2 hover:underline"
              >
                <Scale class="size-4" aria-hidden="true" />
                Rule {{ entry.rule }}
              </RouterLink>
              in the Comprehensive Rules
            </p>
          </div>

          <section v-if="cardsQuery.isPending.value || exampleCards.length" class="mt-8">
            <h2 class="mb-3 text-lg font-semibold">Cards with {{ entry.name }}</h2>
            <CardGridSkeleton
              v-if="cardsQuery.isPending.value"
              :count="8"
              :size-classes="ZONE_CARD_SIZE_GRID_CLASS"
            />
            <template v-else>
              <CardGrid
                :game="game"
                :cards="exampleCards"
                :size-classes="ZONE_CARD_SIZE_GRID_CLASS"
              />
              <Button variant="outline" class="mt-4" as-child>
                <RouterLink :to="browseAll">Browse all cards with {{ entry.name }}</RouterLink>
              </Button>
            </template>
          </section>
        </div>

        <div class="xl:bg-card xl:sticky xl:top-safe-4 xl:rounded-xl xl:border xl:p-4">
          <section v-if="related.length" class="mt-10 xl:mt-0 xl:mb-4">
            <h2 class="text-muted-foreground mb-2 text-xs font-semibold tracking-wide uppercase">
              Related keywords
            </h2>
            <div class="flex flex-wrap gap-2">
              <RouterLink
                v-for="item in related"
                :key="item.slug"
                :to="keywordPath(game, item.slug)"
                class="bg-muted hover:bg-accent hover:text-accent-foreground rounded-md px-2.5 py-1 text-sm transition-colors"
              >
                {{ item.name }}
              </RouterLink>
            </div>
          </section>

          <nav
            aria-label="Glossary A to Z"
            class="mt-10 flex items-center justify-between gap-4 border-t pt-6 text-sm xl:mt-0 xl:grid xl:grid-cols-2 xl:gap-x-3 xl:gap-y-2 xl:pt-4 xl:first:border-t-0 xl:first:pt-0"
          >
            <RouterLink
              v-if="previous"
              :to="keywordPath(game, previous.slug)"
              class="text-muted-foreground hover:text-foreground inline-flex items-center gap-1.5 transition-colors"
            >
              <ArrowLeft class="size-4" />
              {{ previous.name }}
            </RouterLink>
            <span v-else />
            <RouterLink :to="glossaryPath(game)" class="hover:underline xl:order-last xl:col-span-2"
              >All keywords</RouterLink
            >
            <RouterLink
              v-if="next"
              :to="keywordPath(game, next.slug)"
              class="text-muted-foreground hover:text-foreground inline-flex items-center gap-1.5 transition-colors xl:justify-self-end xl:text-right"
            >
              {{ next.name }}
              <ArrowRight class="size-4" />
            </RouterLink>
            <span v-else />
          </nav>
        </div>
      </div>
    </template>
  </div>
</template>
