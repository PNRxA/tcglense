<script setup lang="ts">
import { computed, ref, toRef, watch } from 'vue'
import { Check, ChevronLeft, ChevronRight, Search } from '@lucide/vue'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import LoadingRow from '@/components/cards/LoadingRow.vue'
import ProductImage from '@/components/products/ProductImage.vue'
import { useDebounced } from '@/composables/useDebounced'
import { useDraftProductsQuery } from '@/composables/useDraft'
import type { Product } from '@/lib/api'

// Pick the product to draft: the server's draftable list (every booster a draft-style one),
// searched by name, as a grid of selectable tiles. A tile is a button, not the product
// page's link — choosing a product here is a form input, and the page is one click away on
// the product itself.
const props = defineProps<{ game: string }>()
const selected = defineModel<Product | null>({ required: true })

const game = toRef(props, 'game')
const search = ref('')
const q = useDebounced(() => search.value.trim(), 300)
const page = ref(1)
watch(q, () => {
  page.value = 1
})

const products = useDraftProductsQuery(game, q, page)
const rows = computed(() => products.data.value?.data ?? [])
const hasMore = computed(() => products.data.value?.has_more ?? false)
</script>

<template>
  <section class="space-y-3" aria-labelledby="draft-product-heading">
    <div class="flex flex-wrap items-end justify-between gap-2">
      <h2 id="draft-product-heading" class="text-sm font-medium">1. Choose the boosters</h2>
      <label class="relative w-full sm:w-64">
        <span class="sr-only">Search draftable products</span>
        <Search
          class="text-muted-foreground pointer-events-none absolute top-1/2 left-2.5 size-4 -translate-y-1/2"
          aria-hidden="true"
        />
        <Input v-model="search" type="search" placeholder="Search products…" class="pl-8" />
      </label>
    </div>

    <LoadingRow v-if="products.isPending.value" label="Loading draftable products…" />
    <p v-else-if="products.isError.value" class="text-destructive text-sm">
      Couldn't load the draftable products. Please retry.
    </p>
    <p
      v-else-if="!rows.length"
      class="text-muted-foreground bg-card rounded-xl border p-6 text-center text-sm"
    >
      {{
        q
          ? `No draftable product matches “${q}”.`
          : 'No product with draft or play boosters in the catalog yet.'
      }}
    </p>
    <ul
      v-else
      class="grid grid-cols-3 gap-3 sm:grid-cols-4 md:grid-cols-6"
      :class="{ 'opacity-60': products.isPlaceholderData.value }"
    >
      <li v-for="product in rows" :key="product.id">
        <button
          type="button"
          class="group focus-visible:ring-ring/50 relative w-full rounded-lg p-1 text-left outline-none focus-visible:ring-2"
          :class="selected?.id === product.id ? 'bg-primary/10 ring-primary ring-2' : ''"
          :aria-pressed="selected?.id === product.id"
          @click="selected = product"
        >
          <ProductImage
            :game="game"
            :id="product.id"
            :name="product.name"
            :has-image="product.has_image"
            size="small"
          />
          <span
            v-if="selected?.id === product.id"
            class="bg-primary text-primary-foreground absolute top-2 right-2 rounded-full p-0.5"
          >
            <Check class="size-3.5" aria-hidden="true" />
          </span>
          <span class="mt-1 line-clamp-2 text-xs font-medium" :title="product.name">{{
            product.name
          }}</span>
        </button>
      </li>
    </ul>

    <div v-if="page > 1 || hasMore" class="flex items-center justify-end gap-2 text-sm">
      <Button
        type="button"
        variant="outline"
        size="sm"
        :disabled="page <= 1"
        aria-label="Previous page"
        @click="page -= 1"
      >
        <ChevronLeft class="size-4" aria-hidden="true" />
      </Button>
      <span class="text-muted-foreground tabular-nums">Page {{ page }}</span>
      <Button
        type="button"
        variant="outline"
        size="sm"
        :disabled="!hasMore"
        aria-label="Next page"
        @click="page += 1"
      >
        <ChevronRight class="size-4" aria-hidden="true" />
      </Button>
    </div>
  </section>
</template>
