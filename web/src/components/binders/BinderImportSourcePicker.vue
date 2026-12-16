<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { LoaderCircle, Package, Search, X } from '@lucide/vue'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import SegmentedToggle from '@/components/shared/SegmentedToggle.vue'
import { useSetsQuery } from '@/composables/useCatalog'
import { useDebounced } from '@/composables/useDebounced'
import { useProductsQuery } from '@/composables/useProducts'
import type { BinderImportForm, BinderImportKind } from '@/lib/binderImport'

// The import's source: a set (the game's set list, filtered here — it's already warm from the
// catalog) or a sealed product (the products search, newest first so a Secret Lair drop is near
// the top). Once one is picked it shows as a chip with "Change". Only products with a fixed card
// list can be imported; the dry run says so for any other, so the search isn't narrowed here.
const props = defineProps<{ game: string }>()
const form = defineModel<BinderImportForm>('form', { required: true })

const MAX_HITS = 8
const KINDS = [
  { value: 'set', label: 'Set' },
  { value: 'product', label: 'Sealed product' },
] as const

const kind = computed({
  get: () => form.value.kind,
  set: (value: BinderImportKind) => (form.value = { ...form.value, kind: value }),
})
const term = ref('')
watch(kind, () => (term.value = ''))

const game = computed(() => props.game)
const sets = useSetsQuery(game)
const setHits = computed(() => {
  const all = sets.data.value?.data ?? []
  const words = term.value.trim().toLowerCase().split(/\s+/).filter(Boolean)
  const hits = words.length
    ? all.filter((set) => {
        const hay = `${set.name} ${set.code}`.toLowerCase()
        return words.every((w) => hay.includes(w))
      })
    : all
  return hits.filter((set) => set.card_count > 0).slice(0, MAX_HITS)
})

const productTerm = useDebounced(() => term.value.trim(), 250)
const products = useProductsQuery(game, {
  page: ref(1),
  query: productTerm,
  set: ref(''),
  type: ref(''),
  sort: ref(''),
  defaultSort: 'released:desc',
})
const productHits = computed(() => (products.data.value?.data ?? []).slice(0, MAX_HITS))

const chosen = computed(() =>
  form.value.kind === 'set'
    ? form.value.setCode
      ? { name: form.value.setName, detail: form.value.setCode.toUpperCase() }
      : null
    : form.value.productId
      ? { name: form.value.productName, detail: 'Sealed product' }
      : null,
)
const pending = computed(() =>
  kind.value === 'set' ? sets.isPending.value : products.isFetching.value,
)

function pickSet(code: string, name: string) {
  form.value = { ...form.value, setCode: code, setName: name }
}
function pickProduct(id: string, name: string) {
  form.value = { ...form.value, productId: id, productName: name }
}
function change() {
  form.value =
    form.value.kind === 'set'
      ? { ...form.value, setCode: '', setName: '' }
      : { ...form.value, productId: '', productName: '' }
}

function year(date: string | null): string {
  return date ? date.slice(0, 4) : ''
}
</script>

<template>
  <div class="space-y-2">
    <SegmentedToggle v-model="kind" :options="KINDS" label="Import from" />

    <div
      v-if="chosen"
      class="bg-muted/50 flex items-center justify-between gap-2 rounded-md border px-3 py-2"
    >
      <p class="min-w-0 text-sm">
        <span class="block truncate font-medium">{{ chosen.name }}</span>
        <span class="text-muted-foreground text-xs">{{ chosen.detail }}</span>
      </p>
      <Button type="button" variant="ghost" size="sm" @click="change">
        <X class="size-4" /> Change
      </Button>
    </div>

    <template v-else>
      <div class="relative">
        <Search
          class="text-muted-foreground pointer-events-none absolute top-1/2 left-2.5 size-4 -translate-y-1/2"
          aria-hidden="true"
        />
        <Input
          v-model="term"
          class="pl-8"
          :placeholder="kind === 'set' ? 'Search sets by name or code…' : 'Search sealed products…'"
          :aria-label="kind === 'set' ? 'Search sets' : 'Search sealed products'"
        />
      </div>
      <p v-if="kind === 'product'" class="text-muted-foreground text-xs">
        Products with a fixed card list — a deck, a Secret Lair drop. Boosters can't be imported.
      </p>
      <p
        v-if="pending"
        class="text-muted-foreground flex items-center gap-2 py-2 text-sm"
        aria-live="polite"
      >
        <LoaderCircle class="size-4 animate-spin" aria-hidden="true" /> Searching…
      </p>
      <ul
        v-else
        class="max-h-56 divide-y overflow-y-auto rounded-md border"
        :aria-label="kind === 'set' ? 'Sets' : 'Sealed products'"
      >
        <template v-if="kind === 'set'">
          <li v-for="set in setHits" :key="set.code">
            <button
              type="button"
              class="hover:bg-muted flex w-full items-center gap-2 px-3 py-2 text-left text-sm outline-none focus-visible:bg-muted"
              @click="pickSet(set.code, set.name)"
            >
              <span class="min-w-0 flex-1 truncate">{{ set.name }}</span>
              <span class="text-muted-foreground shrink-0 text-xs tabular-nums">
                {{ set.code.toUpperCase() }} · {{ set.card_count.toLocaleString() }} cards
                <template v-if="set.released_at"> · {{ year(set.released_at) }}</template>
              </span>
            </button>
          </li>
          <li v-if="setHits.length === 0" class="text-muted-foreground px-3 py-3 text-sm">
            No sets match.
          </li>
        </template>
        <template v-else>
          <li v-for="product in productHits" :key="product.id">
            <button
              type="button"
              class="hover:bg-muted flex w-full items-center gap-2 px-3 py-2 text-left text-sm outline-none focus-visible:bg-muted"
              @click="pickProduct(product.id, product.name)"
            >
              <Package class="text-muted-foreground size-4 shrink-0" aria-hidden="true" />
              <span class="min-w-0 flex-1 truncate">{{ product.name }}</span>
              <span class="text-muted-foreground shrink-0 text-xs">
                {{ product.set_code.toUpperCase() }}
                <template v-if="product.released_at"> · {{ year(product.released_at) }}</template>
              </span>
            </button>
          </li>
          <li v-if="productHits.length === 0" class="text-muted-foreground px-3 py-3 text-sm">
            No products match.
          </li>
        </template>
      </ul>
    </template>
  </div>
</template>
