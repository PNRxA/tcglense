<script setup lang="ts">
import { Tablet } from '@lucide/vue'
import DevicesPage from '@/components/devices/DevicesPage.vue'
import CardDisplayCard from '@/components/cardDisplays/CardDisplayCard.vue'
import CardDisplayPairingHelp from '@/components/cardDisplays/CardDisplayPairingHelp.vue'
import CardDisplaysDisabledNotice from '@/components/cardDisplays/CardDisplaysDisabledNotice.vue'
import { useCardDisplays } from '@/composables/cardDisplayQueries'
import { MAX_CARD_DISPLAYS } from '@/lib/api'
import { usePageMeta } from '@/lib/seo'

// `/card-displays` — the signed-in user's paired e-paper card displays. App-only, so noindex.
usePageMeta({ title: 'Card displays', canonicalPath: '/card-displays', noindex: true })

const { query, displays, cardDisplaysEnabled } = useCardDisplays({ poll: true })
</script>

<template>
  <DevicesPage
    title="Card displays"
    :icon="Tablet"
    pair-to="/card-displays/pair"
    noun="card display"
    noun-plural="card displays"
    :enabled="cardDisplaysEnabled"
    :query="query"
    :count="displays.length"
    :max="MAX_CARD_DISPLAYS"
  >
    <template #intro>
      An e-paper display that shows one card: choose Send to display on any card's page, and it
      picks the card up the next time it wakes.
    </template>
    <template #disabled><CardDisplaysDisabledNotice /></template>
    <template #help><CardDisplayPairingHelp /></template>
    <CardDisplayCard v-for="display in displays" :key="display.id" :display="display" />
  </DevicesPage>
</template>
