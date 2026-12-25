<script setup lang="ts">
import { computed, toRef } from 'vue'
import { useRoute, useRouter, type LocationQueryRaw } from 'vue-router'
import UpdatingCue from '@/components/cards/UpdatingCue.vue'
import PageBreadcrumbs from '@/components/PageBreadcrumbs.vue'
import ProductGrid from '@/components/products/ProductGrid.vue'
import ProductGridSkeleton from '@/components/products/ProductGridSkeleton.vue'
import BrowseFrame from '@/components/cards/BrowseFrame.vue'
import BrowseHeader from '@/components/cards/BrowseHeader.vue'
import CardSizeMenu from '@/components/cards/CardSizeMenu.vue'
import CardSortMenu from '@/components/cards/CardSortMenu.vue'
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select'
import { useCardSearch } from '@/composables/useCardSearch'
import { useGameName } from '@/composables/useCatalog'
import { useCollectionProductCounts } from '@/composables/useCollection'
import { useWishlistProductCounts } from '@/composables/useWishlist'
import {
  PRODUCT_PAGE_SIZE,
  useProductFacetsQuery,
  useProductsQuery,
} from '@/composables/useProducts'
import { useClampPage } from '@/composables/useClampPage'
import { PRODUCT_SORT_OPTIONS, productDefaultSortFor } from '@/lib/cardSort'
import { productTypeLabel } from '@/lib/productType'
import { pageMetaOptions, sealedBrowsePageMeta } from '@/lib/pageMeta'
import { usePageMeta } from '@/lib/seo'

// Serves both the flat all-products browse (`/sealed/:game/products`) and a set-scoped browse
// (`/sealed/:game/sets/:code`) — the click-through target of the landing's set tiles. `code`
// (undefined = the all-products view) is the only per-route difference: it pins the set filter
// and hides the set `<Select>`.
const props = defineProps<{ game: string; code?: string }>()
const game = toRef(props, 'game')
const scoped = computed(() => !!props.code)
// The scoped code as the catalog stores it: set codes are lowercase, and the API matches the
// URL's code case-insensitively (`/sealed/mtg/sets/BLB` is the `blb` page, canonical included).
const scopedCode = computed(() => props.code?.toLowerCase())

// The set + type filters live in the URL. reka's Select can't hold '' as a value (it reserves
// it for "no selection"), so an `all` sentinel means "no filter". Writes merge into the
// existing query, reset paging, and drop the key when cleared. Declared before the sort
// controls below so the per-set sort default can key on the active set.
const route = useRoute()
const router = useRouter()
const ALL = 'all'
function patchFilter(key: 'set' | 'type', value: string) {
  const next: LocationQueryRaw = { ...route.query }
  if (value === ALL) delete next[key]
  else next[key] = value
  delete next.page
  router.replace({ query: next })
}
function readFilter(key: 'set' | 'type'): string {
  const raw = route.query[key]
  return typeof raw === 'string' && raw ? raw : ''
}
const setFilter = computed(() => readFilter('set'))
const typeFilter = computed(() => readFilter('type'))
const setSelect = computed({
  get: () => setFilter.value || ALL,
  set: (value: string) => patchFilter('set', value),
})
const typeSelect = computed({
  get: () => typeFilter.value || ALL,
  set: (value: string) => patchFilter('type', value),
})

// The active set: the scoped route's `code`, else the in-URL set filter (any `?set=` is ignored
// in scoped mode, where the set `<Select>` is hidden). Drives the products query and the
// per-set sort default below.
const effectiveSet = computed(() => (scoped.value ? (scopedCode.value ?? '') : setFilter.value))

// Secret Lair is a rolling series of individually-dated drops, so its sealed products default
// to newest-first; every other set keeps the name-A→Z default. A computed (not a constant) so
// switching the set filter re-clamps the committed sort through useCardSearch's reactive
// `defaultSort` seam.
const productDefaultSort = computed(() => productDefaultSortFor(effectiveSet.value))

// Page, name search and sort live in the URL (shared with useCardSearch, same as the card
// browse views). Note `q` here matches each word as an order-independent name substring (all
// words must be present), not Scryfall syntax (issue #273).
const { page, searchInput, query, sort } = useCardSearch(
  productDefaultSort,
  PRODUCT_SORT_OPTIONS.map((option) => option.value),
)

const gameName = useGameName(game)

const facetsQuery = useProductFacetsQuery(game)
const typeOptions = computed(() => facetsQuery.data.value?.data.types ?? [])
const setOptions = computed(() => facetsQuery.data.value?.data.sets ?? [])

// Set-scoped mode: resolve the scoped set's display name from the facet list (fallback to the
// upper-cased code) for the heading + breadcrumb. The unscoped view keeps the in-URL set
// filter; either way `effectiveSet` (above) is what the products query is pinned to.
const scopedSetRef = computed(() => setOptions.value.find((s) => s.code === scopedCode.value))
const heading = computed(() =>
  scoped.value
    ? (scopedSetRef.value?.name ?? scopedCode.value?.toUpperCase() ?? '')
    : 'All products',
)

// Title, description and canonical — lib/pageMeta.ts, which the API mirrors when it serves a
// set-scoped URL's HTML. A scoped code the facet list doesn't hold (no product in that set)
// is a soft 404 once the list has loaded: `noindex`, matching the API's real 404.
const meta = computed(() =>
  sealedBrowsePageMeta(
    game.value,
    gameName.value,
    scopedCode.value,
    heading.value,
    scoped.value && facetsQuery.isSuccess.value && !scopedSetRef.value,
  ),
)
usePageMeta(pageMetaOptions(() => meta.value))

const productsQuery = useProductsQuery(game, {
  page,
  query,
  set: effectiveSet,
  type: typeFilter,
  sort,
  defaultSort: productDefaultSort,
})

const products = computed(() => productsQuery.data.value?.data ?? [])
const total = computed(() => productsQuery.data.value?.total ?? 0)
// Resting wanted-count badges for the tiles' quick-add controls: one POST per 60-product
// page, far under the id caps. Signed out returns `{}` (the hook is auth-safe), so the grid
// renders no controls anyway.
const { ownership: wanted } = useWishlistProductCounts(game, products)
const { ownership: owned } = useCollectionProductCounts(game, products)
useClampPage(page, () => ({
  ready: productsQuery.isSuccess.value,
  total: total.value,
  pageSize: PRODUCT_PAGE_SIZE,
}))
</script>

<template>
  <div class="mx-auto max-w-page px-4 pt-6 pb-10">
    <PageBreadcrumbs
      :items="[
        { label: 'Sealed', to: '/sealed' },
        { label: gameName, to: `/sealed/${game}` },
        { label: heading },
      ]"
    />
    <BrowseHeader :title="heading" />

    <BrowseFrame
      v-model:search="searchInput"
      v-model:page="page"
      placeholder="Search sealed products…"
      search-label="Search sealed products"
      :card-syntax="false"
      :page-size="PRODUCT_PAGE_SIZE"
      :total="total"
      :loading="productsQuery.isPlaceholderData.value"
      :has-results="products.length > 0 && !productsQuery.isError.value"
    >
      <template #actions>
        <!-- The set filter is an in-page filter on the all-products view; the set-scoped view is
             pinned to its set, so it hides the select entirely. -->
        <Select v-if="!scoped" v-model="setSelect">
          <SelectTrigger class="w-28 xl:w-36" aria-label="Filter by set">
            <SelectValue placeholder="All sets" />
          </SelectTrigger>
          <SelectContent>
            <SelectItem :value="ALL">All sets</SelectItem>
            <SelectItem v-for="s in setOptions" :key="s.code" :value="s.code">
              {{ s.name ?? s.code.toUpperCase() }}
            </SelectItem>
          </SelectContent>
        </Select>
        <Select v-model="typeSelect">
          <SelectTrigger class="w-28 xl:w-36" aria-label="Filter by product type">
            <SelectValue placeholder="All types" />
          </SelectTrigger>
          <SelectContent>
            <SelectItem :value="ALL">All types</SelectItem>
            <SelectItem v-for="t in typeOptions" :key="t" :value="t">
              {{ productTypeLabel(t) }}
            </SelectItem>
          </SelectContent>
        </Select>
        <CardSortMenu v-model="sort" :options="PRODUCT_SORT_OPTIONS" />
        <CardSizeMenu compact />
      </template>

      <template #count>
        <template v-if="productsQuery.isFetching.value && !products.length">Searching…</template>
        <!-- Refetching over stale results (page/filter change held by keepPreviousData):
             an honest in-flight cue rather than silently showing the old total. -->
        <UpdatingCue
          v-else-if="productsQuery.isFetching.value && productsQuery.isPlaceholderData.value"
        />
        <template v-else
          >{{ total.toLocaleString() }} {{ total === 1 ? 'product' : 'products' }}</template
        >
        <span v-if="query" class="text-muted-foreground font-normal"> matching “{{ query }}”</span>
      </template>

      <ProductGridSkeleton v-if="productsQuery.isPending.value" />
      <p v-else-if="productsQuery.isError.value" class="text-destructive py-12">
        Couldn't load sealed products. Please retry.
      </p>
      <p v-else-if="!products.length" class="text-muted-foreground py-12">
        No sealed products found.
      </p>
      <ProductGrid v-else :game="game" :products="products" :owned="owned" :wanted="wanted" />
    </BrowseFrame>
  </div>
</template>
