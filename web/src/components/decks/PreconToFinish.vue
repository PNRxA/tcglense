<script setup lang="ts">
import { computed, ref, toRef, useId } from 'vue'
import { ChevronDown, CircleCheck, ShoppingCart } from '@lucide/vue'
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card'
import LoadingRow from '@/components/cards/LoadingRow.vue'
import NeededCardGrid from '@/components/decks/NeededCardGrid.vue'
import BuyListDialog, { type BuyListSource } from '@/components/wishlist/BuyListDialog.vue'
import { useBuildablePreconQuery } from '@/composables/useBuildablePrecons'
import { useCurrency } from '@/composables/useCurrency'
import { getBuildablePreconBuyList } from '@/lib/api'
import {
  buildableCostLine,
  buildableProgressLine,
  isComplete,
  preconNeedTitle,
  preconPriceTitle,
  preconWantLine,
} from '@/lib/buildablePrecons'

// "To finish" on a precon's page (issue #762): what the signed-in reader's collection still
// lacks of this deck, what that costs at the cheapest printings, the missing cards themselves
// and the bulk-buy flow — the deck page's `DeckToFinish` idea, for a deck that isn't theirs.
//
// The read is an Analytics-class collection read, so the panel is closed until asked: the page
// view costs nothing, and opening it fetches once (then trusts the answer for a while; any
// collection write — the page's own "Add to collection" included — invalidates it). The view
// mounts it only for a signed-in reader.
//
// It counts by **card** — any printing, regular and foil together — which is not what the
// list's "own N" chips count (the exact printing). The panel says so, so a card it calls
// covered beside a list row with no chip reads as the two answering different questions
// rather than contradicting each other.
const props = defineProps<{
  game: string
  slug: string
  /** Whether the precon ships a sideboard — the panel names it as not counted only then. */
  hasSideboard?: boolean
}>()

const open = ref(false)
const bodyId = useId()
const detail = useBuildablePreconQuery(toRef(props, 'game'), toRef(props, 'slug'), open)
const summary = computed(() => detail.data.value?.summary ?? null)
const missing = computed(() => detail.data.value?.data ?? [])

const money = useCurrency()
const progress = computed(() => (summary.value ? buildableProgressLine(summary.value) : ''))
const cost = computed(() =>
  summary.value ? buildableCostLine(summary.value, money.formatUsd) : null,
)
// The money isn't priced at all, though cards are missing: say so rather than leave the
// reader wondering whether the cost line failed to load.
const unpricedOnly = computed(
  () => !!summary.value && !isComplete(summary.value) && cost.value === null,
)

// "Buy all" through the shared dialog, with this precon's buy-list read plugged in — the same
// missing list as the grid below, so the cart can't disagree with it.
const buySource = computed<BuyListSource>(() => ({
  key: ['collection-buildable-buy-list', props.game, props.slug],
  load: (token: string) => getBuildablePreconBuyList(token, props.game, props.slug),
}))
</script>

<template>
  <Card class="mb-6 gap-3 py-4" data-testid="precon-to-finish">
    <CardHeader class="flex flex-row items-center justify-between gap-3 space-y-0 pb-0">
      <CardTitle class="flex items-center gap-2 text-base">
        <ShoppingCart class="size-4" aria-hidden="true" /> To finish from your collection
      </CardTitle>
      <button
        type="button"
        class="text-muted-foreground hover:text-foreground focus-visible:ring-ring/50 flex shrink-0 items-center gap-1 rounded-sm text-xs font-medium outline-none focus-visible:ring-3"
        :aria-expanded="open"
        :aria-controls="open ? bodyId : undefined"
        @click="open = !open"
      >
        {{ open ? 'Hide' : 'Show what’s missing' }}
        <ChevronDown
          class="size-3.5 transition-transform"
          :class="open ? 'rotate-180' : ''"
          aria-hidden="true"
        />
      </button>
    </CardHeader>
    <CardContent>
      <p v-if="!open" class="text-muted-foreground text-xs">
        The cards this deck still needs beyond what your collection holds, and what they cost.
      </p>
      <div v-else :id="bodyId" class="space-y-3">
        <LoadingRow v-if="detail.isPending.value" label="Checking your collection…" />
        <p v-else-if="detail.isError.value" class="text-destructive text-sm">
          Couldn't compare this deck with your collection. Please retry.
        </p>
        <template v-else-if="summary">
          <p
            v-if="isComplete(summary)"
            class="text-success inline-flex items-center gap-1.5 text-sm font-medium"
          >
            <CircleCheck class="size-4 shrink-0" aria-hidden="true" />
            Your collection already covers every card in this deck.
          </p>
          <div v-else class="flex flex-wrap items-center justify-between gap-3">
            <p class="text-sm tabular-nums">
              {{ progress }}
              <span v-if="cost" class="text-muted-foreground" :title="cost.title">
                · {{ cost.text }}
              </span>
              <span v-else-if="unpricedOnly" class="text-muted-foreground">
                · no prices for the missing cards
              </span>
            </p>
            <!-- Straight to a store's bulk-entry page with the missing cards. -->
            <BuyListDialog :game="game" :source="buySource" cards-only />
          </div>
          <p class="text-muted-foreground text-xs">
            Any printing you own counts here, foil and regular together — the owned counts on the
            deck’s card list are for its exact printing. Basic lands aren’t part of the
            percentage<template v-if="hasSideboard">, and the sideboard isn’t counted</template>.
          </p>
          <NeededCardGrid
            v-if="missing.length > 0"
            :game="game"
            :entries="missing"
            :want-line="preconWantLine"
            :need-title="preconNeedTitle"
            :price-title="preconPriceTitle"
          />
        </template>
      </div>
    </CardContent>
  </Card>
</template>
