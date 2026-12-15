<script setup lang="ts">
import { computed } from 'vue'
import CardImage from '@/components/cards/CardImage.vue'
import { useCurrency } from '@/composables/useCurrency'
import { useDetailModalLink } from '@/composables/useDetailModalLink'
import type { TradeLine, TradePickRow } from '@/lib/api'
import { tradeLinePrice } from '@/lib/trade'

// One row of a trade list — a printing in one finish, how many copies change hands and what
// they come to. The suggestion's picks and the full match lists share it; a full-list row
// passes a `context` line (who holds how many, how many are wanted). A click opens the shared
// card detail modal over the page through the one `useDetailModalLink` seam, keeping a real
// href for modifier / middle clicks.
const props = defineProps<{
  game: string
  line: TradeLine | TradePickRow
  context?: string
}>()
const money = useCurrency()
const { hrefFor, onActivate, warm } = useDetailModalLink()

const card = computed(() => props.line.card)
const metaText = computed(
  () => `${card.value.set_code.toUpperCase()} · #${card.value.collector_number}`,
)
const price = computed(() => tradeLinePrice(props.line, money.formatUsd))
</script>

<template>
  <a
    :href="hrefFor('card', game, card.id)"
    class="group hover:bg-muted/50 -mx-2 flex items-center gap-3 rounded-md px-2 py-1.5"
    data-testid="trade-line"
    @click="onActivate($event, 'card', game, card.id)"
    @pointerenter="warm('card')"
    @focusin="warm('card')"
  >
    <CardImage
      :game="game"
      :id="card.id"
      :name="card.name"
      :has-image="card.has_image"
      size="small"
      class="w-10 shrink-0"
    />
    <div class="min-w-0 flex-1">
      <p class="flex min-w-0 items-center gap-1.5 text-sm font-medium">
        <span class="text-muted-foreground shrink-0 tabular-nums">{{ line.quantity }}×</span>
        <span class="truncate group-hover:underline" :title="card.name">{{ card.name }}</span>
        <span
          v-if="line.finish === 'foil'"
          class="bg-foil/15 text-foil shrink-0 rounded-md px-1.5 py-0.5 text-[0.65rem] leading-none font-semibold"
        >
          Foil
        </span>
      </p>
      <p class="text-muted-foreground truncate text-xs">
        {{ metaText }}<template v-if="context"> · {{ context }}</template>
      </p>
    </div>
    <div class="shrink-0 text-right">
      <p
        class="text-sm tabular-nums"
        :class="price.priced ? 'font-semibold' : 'text-muted-foreground italic'"
      >
        {{ price.total }}
      </p>
      <p v-if="price.unit" class="text-muted-foreground text-xs tabular-nums">{{ price.unit }}</p>
    </div>
  </a>
</template>
