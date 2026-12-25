<script setup lang="ts">
import { computed } from 'vue'
import SetPriceAlertButton from '@/components/alerts/SetPriceAlertButton.vue'
import CardBinderRefs from '@/components/binders/CardBinderRefs.vue'
import SendToDisplayButton from '@/components/cardDisplays/SendToDisplayButton.vue'
import CollectionControls from '@/components/collection/CollectionControls.vue'
import PrintCardButton from '@/components/printers/PrintCardButton.vue'
import { cardAlertFinishes } from '@/lib/alertFinishes'
import type { AlertFinish, Card } from '@/lib/api'

// Everything a visitor can do with this printing: count it in the collection or wish list,
// watch its price, print it or send it to a display — and which binders already hold it.
const props = defineProps<{ game: string; card: Card }>()

// The finishes this card is actually priced in — regular, foil and, since issue #676, etched —
// so the price-alert dialog offers only those (a regular-only card shows no finish picker).
// The rule lives in lib/alertFinishes.ts, the client mirror of the API's finish vocabulary.
const alertFinishes = computed<AlertFinish[]>(() => cardAlertFinishes(props.card.prices))
</script>

<template>
  <div class="space-y-4">
    <!-- Track how many copies you own, and how many you want to buy — the wish-list twin
      (issue #167). Both gate internally on auth, so signed-out visitors see the nudges. -->
    <CollectionControls :game="game" :card="card" />
    <CollectionControls :game="game" :card="card" list="wishlist" />

    <!-- The actions share a row where they fit and wrap where they don't. -->
    <div class="flex flex-wrap gap-2 *:min-w-fit *:flex-1">
      <!-- Watch this card's price (issue #525). Shown to everyone: the dialog nudges
        signed-out visitors to make an account. -->
      <SetPriceAlertButton
        :game="game"
        target-kind="card"
        :external-id="card.id"
        :name="card.name"
        :finishes="alertFinishes"
      />

      <!-- Print this card on a paired thermal printer. Renders nothing unless the signed-in
        user has at least one printer (and the server has printers on). -->
      <PrintCardButton :game="game" :card="card" />

      <!-- …or show it on a paired e-paper display, on the same terms. -->
      <SendToDisplayButton :game="game" :card="card" />
    </div>

    <!-- Which of your binders hold a copy of this exact printing, and on which page.
      Signed-in only; renders nothing until a binder holds it. -->
    <CardBinderRefs :game="game" :id="card.id" />
  </div>
</template>
