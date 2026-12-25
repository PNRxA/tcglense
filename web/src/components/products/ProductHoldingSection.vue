<script setup lang="ts">
import { computed, toRef } from 'vue'
import SetGridSkeleton from '@/components/cards/SetGridSkeleton.vue'
import SetCountTile from '@/components/shared/SetCountTile.vue'
import { useCollectionProductSetsQuery } from '@/composables/useCollection'
import { useWishlistProductSetsQuery } from '@/composables/useWishlist'
import { usePublicCollectionProductSetsQuery } from '@/composables/usePublicCollection'
import { usePublicWishlistProductSetsQuery } from '@/composables/usePublicWishlist'
import { useSetsQuery } from '@/composables/useCatalog'
import { useCurrency } from '@/composables/useCurrency'
import type { CardListTarget } from '@/composables/useOwnedCountEditor'
import type { CardSet } from '@/lib/api'
import { SET_TILE_GRID_CLASS } from '@/lib/setTileGrid'

// The sealed-products side of the holdings landings (HoldingsSection's "Sealed products" choice):
// like the cards side, it shows the set tiles you click into (a set-scoped products list) rather
// than the products inline. One tile per set the user holds sealed products in, newest set first.
// Authed surfaces pass `list` (their token'd queries); a public surface adds `handle` (the
// token-less handle-keyed queries), the read-only mirror whose tiles link under
// `/u/{handle}[/wishlist]`. The counts and value sit in the landing's overview card, the section's
// links in HoldingsSection's heading row.
const props = defineProps<{
  game: string
  list?: CardListTarget
  handle?: string
}>()
defineSlots<{ empty?: () => unknown }>()
const game = toRef(props, 'game')
const money = useCurrency()

// A public handle is fixed per mount (like `list`), so the query hooks below select once.
const handle = computed(() => props.handle ?? '')
const isWishlist = props.list === 'wishlist'
const basePath = computed(() =>
  props.handle
    ? isWishlist
      ? `/u/${props.handle}/wishlist`
      : `/u/${props.handle}`
    : isWishlist
      ? '/wishlist'
      : '/collection',
)

// Every held-product set (unpaginated, newest set first) — the tiles. Known to be
// empty, the caller's `empty` slot shows instead.
const setsQuery = props.handle
  ? isWishlist
    ? usePublicWishlistProductSetsQuery(handle, game)
    : usePublicCollectionProductSetsQuery(handle, game)
  : isWishlist
    ? useWishlistProductSetsQuery(game)
    : useCollectionProductSetsQuery(game)
const sets = computed(() => setsQuery.data.value?.data ?? [])

// The public (cached) catalog set list — the same source the card landing uses — resolves each
// held-set code to its catalog row for the tile's icon + release date. A held set with no
// catalog row is simply absent from the map (the tile falls back gracefully).
const catalogSetsQuery = useSetsQuery(game)
const catalogSetByCode = computed(() => {
  const map: Record<string, CardSet> = {}
  for (const set of catalogSetsQuery.data.value?.data ?? []) map[set.code] = set
  return map
})
</script>

<template>
  <SetGridSkeleton v-if="setsQuery.isPending.value" :count="3" />
  <section v-else-if="sets.length" aria-label="Sealed products">
    <!-- One tile per held-product set (server order = newest set first), each linking to the
         surface's set-scoped products list — like the cards side's grid. -->
    <div :class="SET_TILE_GRID_CLASS">
      <SetCountTile
        v-for="set in sets"
        :key="set.code"
        :game="game"
        :code="set.code"
        :name="set.name"
        :count="set.unique_products"
        :copies="set.total_products"
        :catalog-set="catalogSetByCode[set.code]"
        :to="`${basePath}/${game}/products/sets/${set.code}`"
        :value="money.formatUsd(set.total_value_usd)"
      />
    </div>
  </section>
  <!-- After the tiles, so a failed background refetch keeps showing the ones it has. -->
  <p v-else-if="setsQuery.isError.value" class="text-destructive py-12">
    Couldn't load sealed products. Please retry.
  </p>
  <slot v-else name="empty" />
</template>
