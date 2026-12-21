<script setup lang="ts">
import { Printer } from '@lucide/vue'
import { RouterLink } from 'vue-router'
import { buttonVariants } from '@/components/ui/button'
import DevicePairPage from '@/components/devices/DevicePairPage.vue'
import PairingHelp from '@/components/printers/PairingHelp.vue'
import PrintersDisabledNotice from '@/components/printers/PrintersDisabledNotice.vue'
import { usePrinterPairing } from '@/composables/usePrinterPairing'
import { usePrintersEnabled } from '@/composables/usePublicConfig'
import { usePageMeta } from '@/lib/seo'

// `/printers/pair` — approve the code a thermal printer printed (its QR lands here with
// `?code=`; requiresAuth carries the full path + query through sign-in). App-only, so noindex.
usePageMeta({ title: 'Pair a printer', canonicalPath: '/printers/pair', noindex: true })

const enabled = usePrintersEnabled()
const pairing = usePrinterPairing()
</script>

<template>
  <DevicePairPage
    :icon="Printer"
    :enabled="enabled"
    :pairing="pairing"
    noun="printer"
    code-label="Code printed by your printer"
  >
    <template #disabled><PrintersDisabledNotice /></template>
    <template #warning>
      Approving lets that device receive the print jobs you send from this account — and nothing
      else: it can't see your collection, decks or account details. If someone sent you this link or
      code, or you didn't just switch on a printer, don't approve it.
    </template>
    <template #paired>
      <p class="text-muted-foreground text-sm">
        The printer picks up its credential within a few seconds. After that you'll find a
        <span class="text-foreground font-medium">Print</span> button on card pages.
      </p>
      <RouterLink to="/printers" :class="buttonVariants()">Manage printers</RouterLink>
    </template>
    <template #help><PairingHelp /></template>
  </DevicePairPage>
</template>
