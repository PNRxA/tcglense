<script setup lang="ts">
import { Tablet } from '@lucide/vue'
import { RouterLink } from 'vue-router'
import { buttonVariants } from '@/components/ui/button'
import DevicePairPage from '@/components/devices/DevicePairPage.vue'
import CardDisplayPairingHelp from '@/components/cardDisplays/CardDisplayPairingHelp.vue'
import CardDisplaysDisabledNotice from '@/components/cardDisplays/CardDisplaysDisabledNotice.vue'
import { useCardDisplayPairing } from '@/composables/useCardDisplayPairing'
import { useCardDisplaysEnabled } from '@/composables/usePublicConfig'
import { usePageMeta } from '@/lib/seo'

// `/card-displays/pair` — approve the code an e-paper display shows (its QR lands here with
// `?code=`; requiresAuth carries the full path + query through sign-in). App-only, so noindex.
usePageMeta({ title: 'Pair a card display', canonicalPath: '/card-displays/pair', noindex: true })

const enabled = useCardDisplaysEnabled()
const pairing = useCardDisplayPairing()
</script>

<template>
  <DevicePairPage
    :icon="Tablet"
    :enabled="enabled"
    :pairing="pairing"
    noun="card display"
    code-label="Code shown on your display"
  >
    <template #disabled><CardDisplaysDisabledNotice /></template>
    <template #warning>
      Approving lets that device show the card you last sent it — and nothing else: it can't see
      your collection, decks or account details. If someone sent you this link or code, or you
      didn't just switch on a display, don't approve it.
    </template>
    <template #paired>
      <p class="text-muted-foreground text-sm">
        The display picks up its credential within a few seconds. Then open any card and choose
        <span class="text-foreground font-medium">Send to display</span>.
      </p>
      <RouterLink to="/card-displays" :class="buttonVariants()">Manage displays</RouterLink>
    </template>
    <template #help><CardDisplayPairingHelp /></template>
  </DevicePairPage>
</template>
