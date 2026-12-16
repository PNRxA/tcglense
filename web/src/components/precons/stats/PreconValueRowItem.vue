<script setup lang="ts">
import { computed } from 'vue'
import { RouterLink } from 'vue-router'
import { ArrowDown, ArrowUp } from '@lucide/vue'
import { useCurrency } from '@/composables/useCurrency'
import { useDetailModalLink } from '@/composables/useDetailModalLink'
import type { PreconValueRow } from '@/lib/api'
import { ratioText } from '@/lib/preconStats'
import { preconPath } from '@/lib/precons'
import { changeDirection, formatSignedMoney } from '@/lib/valueChange'

// One deck against its sealed product's MSRP: the precon (its page), the product (the sealed
// detail modal, the real page as href), the signed difference coloured by status token with an
// arrow so the direction never rides colour alone, and the two figures behind it — the value
// worded as an estimate, the MSRP as the product's.
const props = defineProps<{ game: string; row: PreconValueRow }>()

const money = useCurrency()
const { hrefFor, onActivate, warm } = useDetailModalLink()
const productHref = computed(() => hrefFor('product', props.game, props.row.product_id))
const openProduct = (event: MouseEvent) =>
  onActivate(event, 'product', props.game, props.row.product_id)

const direction = computed(() => changeDirection(props.row.difference_usd))
const difference = computed(
  () => formatSignedMoney(props.row.difference_usd, money.formatUsd) ?? props.row.difference_usd,
)
const tone = computed(() =>
  direction.value === 'up'
    ? 'text-success'
    : direction.value === 'down'
      ? 'text-destructive'
      : 'text-muted-foreground',
)
</script>

<template>
  <div class="flex items-start gap-3 py-2">
    <div class="min-w-0 flex-1">
      <RouterLink
        :to="preconPath(game, row.precon.slug)"
        class="block truncate text-sm font-medium hover:underline"
        :title="row.precon.name"
      >
        {{ row.precon.name }}
      </RouterLink>
      <a
        :href="productHref"
        class="text-muted-foreground block truncate text-xs hover:underline"
        :title="row.product_name"
        @click="openProduct"
        @pointerenter="warm('product')"
        @focus="warm('product')"
      >
        {{ row.product_name }}
      </a>
      <p class="text-muted-foreground mt-0.5 text-xs tabular-nums">
        {{ money.formatUsd(row.value_usd) }} est. vs {{ money.formatUsd(row.msrp_usd) }} MSRP
      </p>
    </div>
    <div class="shrink-0 text-right">
      <p
        class="flex items-center justify-end gap-1 text-sm font-semibold tabular-nums"
        :class="tone"
      >
        <ArrowUp v-if="direction === 'up'" class="size-3.5" aria-hidden="true" />
        <ArrowDown v-else-if="direction === 'down'" class="size-3.5" aria-hidden="true" />
        {{ difference }}
      </p>
      <p class="text-muted-foreground mt-0.5 text-xs tabular-nums">
        {{ ratioText(row.ratio) }} MSRP
      </p>
    </div>
  </div>
</template>
