<script setup lang="ts">
import { computed, toRef } from 'vue'
import { ArrowLeft } from '@lucide/vue'
import { RouterLink } from 'vue-router'
import CardDetailContent from '@/components/cards/CardDetailContent.vue'
import PageBreadcrumbs from '@/components/PageBreadcrumbs.vue'
import { useCardBackLink } from '@/composables/useCardBackLink'
import { useCardQuery } from '@/composables/useCatalog'
import { isNotFound, cardPageMeta, pageMetaOptions } from '@/lib/pageMeta'
import { usePageMeta } from '@/lib/seo'
import { cardCrumbs, type Crumb } from '@/lib/structuredData'

// The full card-detail page. The detail body itself lives in CardDetailContent
// (shared with the browse-grid modal, CardDetailDialog); this view adds what only a
// real page needs — the per-URL meta/JSON-LD and the in-app back link. Its card query
// shares CardDetailContent's ['card', game, id] key, so the two never double-fetch.
const props = defineProps<{ game: string; id: string }>()
const game = toRef(props, 'game')
const id = toRef(props, 'id')

// Shares CardDetailContent's ['card', game, id] key + seeding (see useCardQuery), so the
// page and an overlay never double-fetch. This view reads it only for meta/JSON-LD.
const cardQuery = useCardQuery(game, id)

const card = computed(() => cardQuery.data.value)

// Home › Cards › {Set} › {Card}, shared by the visible trail and the JSON-LD breadcrumb.
const crumbs = computed<Crumb[]>(() => (card.value ? cardCrumbs(game.value, card.value) : []))

// Title (name · set), description, canonical, the card art as the preview image and a
// schema.org `Product` + `BreadcrumbList` — all in lib/pageMeta.ts, which the API mirrors when
// it serves this URL's HTML. An unknown id (the fetch's 404) is a soft 404: `noindex`.
const meta = computed(() => cardPageMeta(game.value, card.value, isNotFound(cardQuery.error.value)))
usePageMeta(pageMetaOptions(() => meta.value))

// The in-app "back" link, mirroring the path the user arrived by (issue #18/#63).
const backLink = useCardBackLink(game, card)
// The "Set price alert" affordance (issue #525) now lives in the shared CardDetailContent body
// (near the prices), so it shows on both this page and the browse-grid modal — see that
// component and SetPriceAlertButton.
</script>

<template>
  <div class="mx-auto max-w-page px-4 pt-6 pb-10">
    <!-- Hierarchy trail (mirrors the JSON-LD BreadcrumbList; adds crawlable set links). The
      back link below stays — it's history-aware (issue #18/#63), a different affordance. -->
    <div v-if="card" class="mb-2 flex flex-wrap items-start justify-between gap-x-6">
      <PageBreadcrumbs :items="crumbs" />
      <RouterLink
        :to="backLink.to"
        class="mb-4 text-muted-foreground hover:text-foreground inline-flex items-center gap-1.5 text-sm"
      >
        <ArrowLeft class="size-4" />
        {{ backLink.label }}
      </RouterLink>
    </div>

    <CardDetailContent :game="game" :id="id" />
  </div>
</template>
