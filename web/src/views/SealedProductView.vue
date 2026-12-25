<script setup lang="ts">
import { computed, toRef } from 'vue'
import { ArrowLeft } from '@lucide/vue'
import { RouterLink } from 'vue-router'
import ProductDetailContent from '@/components/products/ProductDetailContent.vue'
import PageBreadcrumbs from '@/components/PageBreadcrumbs.vue'
import { useProductQuery, useProductContentsQuery } from '@/composables/useProducts'
import { useProductBackLink } from '@/composables/useProductBackLink'
import { isNotFound, pageMetaOptions, sealedProductPageMeta } from '@/lib/pageMeta'
import { usePageMeta } from '@/lib/seo'
import { sealedCrumbs, type Crumb } from '@/lib/structuredData'

// The full sealed-product detail page. The detail body itself lives in ProductDetailContent
// (shared with the browse-grid modal, ProductDetailDialog); this view adds what only a real
// page needs — per-URL meta/JSON-LD, breadcrumbs, and the in-app back link.
const props = defineProps<{ game: string; id: string }>()
const game = toRef(props, 'game')
const id = toRef(props, 'id')

// Shares ProductDetailContent's ['product', game, id] key, so the page and an overlay never
// double-fetch. This view reads it only for meta/JSON-LD and page chrome.
const productQuery = useProductQuery(game, id)
const product = computed(() => productQuery.data.value)

// The product's composition ("what's in the box"), folded into the meta description + JSON-LD.
// Shares the ['product-contents', game, id] key with the <ProductContents> section below, so
// reading it here adds no extra fetch; mounts off the route refs so it loads in parallel and
// progressively upgrades the structured data once it arrives.
const contentsQuery = useProductContentsQuery(game, id)
const components = computed(() => contentsQuery.data.value?.data ?? [])

// The in-app "back" link, mirroring the page the user arrived by — a card's "Sealed
// products" section or the sealed browse — rather than always the browse (issue #203).
const backLink = useProductBackLink(game)
// The "Set price alert" affordance (issue #525) now lives in the shared ProductDetailContent
// body (near the prices), so it shows on both this page and the browse-grid modal — see that
// component and SetPriceAlertButton.

// Home › Sealed › {Product}, shared by the visible trail and the JSON-LD breadcrumb.
const crumbs = computed<Crumb[]>(() =>
  product.value ? sealedCrumbs(game.value, product.value) : [],
)

// Title, description (with "what's in the box" once the composition loads), canonical, the
// product image and a schema.org `Product` + `BreadcrumbList` — all in lib/pageMeta.ts, which
// the API mirrors when it serves this URL's HTML. An unknown id (the fetch's 404) is a soft
// 404: `noindex`.
const meta = computed(() =>
  sealedProductPageMeta(
    game.value,
    product.value,
    components.value,
    isNotFound(productQuery.error.value),
  ),
)
usePageMeta(pageMetaOptions(() => meta.value))
</script>

<template>
  <div class="mx-auto max-w-page px-4 pt-6 pb-10">
    <!-- Hierarchy trail (mirrors the JSON-LD BreadcrumbList; adds a crawlable link to the
      sealed browse). The back link beside it stays — it's history-aware (issue #203). -->
    <div class="mb-2 flex flex-wrap items-start justify-between gap-x-6">
      <PageBreadcrumbs v-if="crumbs.length" :items="crumbs" />
      <RouterLink
        :to="backLink.to"
        class="text-muted-foreground hover:text-foreground mb-4 inline-flex items-center gap-1.5 text-sm"
      >
        <ArrowLeft class="size-4" />
        {{ backLink.label }}
      </RouterLink>
    </div>

    <ProductDetailContent :game="game" :id="id" />
  </div>
</template>
