<script setup lang="ts">
import { LoaderCircle, Printer } from '@lucide/vue'
import { RouterLink } from 'vue-router'
import { buttonVariants } from '@/components/ui/button'
import DevicePairPanel from '@/components/devices/DevicePairPanel.vue'
import PairingHelp from '@/components/printers/PairingHelp.vue'
import PrintersDisabledNotice from '@/components/printers/PrintersDisabledNotice.vue'
import { usePublicConfigQuery, usePrintersEnabled } from '@/composables/usePublicConfig'
import { usePrinterPairing } from '@/composables/usePrinterPairing'
import { usePageMeta } from '@/lib/seo'

// `/printers/pair` — approve the code a thermal printer printed (its QR lands here with
// `?code=`; requiresAuth carries the full path + query through sign-in). App-only, so noindex.
usePageMeta({ title: 'Pair a printer', canonicalPath: '/printers/pair', noindex: true })

const config = usePublicConfigQuery()
const printersEnabled = usePrintersEnabled()
const pairing = usePrinterPairing()
</script>

<template>
  <div class="mx-auto max-w-xl px-4 py-12">
    <h1 class="flex items-center gap-2 text-3xl font-semibold tracking-tight">
      <Printer class="size-7" /> Pair a printer
    </h1>

    <div v-if="config.isPending.value" class="text-muted-foreground mt-8 flex gap-2 text-sm">
      <LoaderCircle class="size-4 animate-spin" /> Loading…
    </div>

    <PrintersDisabledNotice v-else-if="!printersEnabled" class="mt-8" />

    <DevicePairPanel
      v-else
      :pairing="pairing"
      noun="printer"
      code-label="Code printed by your printer"
    >
      <template #warning>
        Approving lets that device receive the print jobs you send from this account — and nothing
        else: it can't see your collection, decks or account details. If someone sent you this link
        or code, or you didn't just switch on a printer, don't approve it.
      </template>
      <template #paired>
        <p class="text-muted-foreground text-sm">
          The printer picks up its credential within a few seconds. After that you'll find a
          <span class="text-foreground font-medium">Print</span> button on card pages.
        </p>
        <RouterLink to="/printers" :class="buttonVariants()">Manage printers</RouterLink>
      </template>
      <template #help><PairingHelp /></template>
    </DevicePairPanel>
  </div>
</template>
