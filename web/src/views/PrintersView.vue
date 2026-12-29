<script setup lang="ts">
import { Printer } from '@lucide/vue'
import DevicesPage from '@/components/devices/DevicesPage.vue'
import PairingHelp from '@/components/printers/PairingHelp.vue'
import PrintAssistantButton from '@/components/printers/PrintAssistantButton.vue'
import PrinterCard from '@/components/printers/PrinterCard.vue'
import PrintersDisabledNotice from '@/components/printers/PrintersDisabledNotice.vue'
import SlipPicker from '@/components/printers/SlipPicker.vue'
import { usePrinters } from '@/composables/printerQueries'
import { MAX_PRINTERS } from '@/lib/api'
import { usePageMeta } from '@/lib/seo'

// `/printers` — the signed-in user's paired thermal printers. App-only, so noindex.
usePageMeta({ title: 'Printers', canonicalPath: '/printers', noindex: true })

const { query, printers, printersEnabled } = usePrinters({ poll: true })
</script>

<template>
  <DevicesPage
    title="Printers"
    :icon="Printer"
    pair-to="/printers/pair"
    noun="printer"
    noun-plural="printers"
    :enabled="printersEnabled"
    :query="query"
    :count="printers.length"
    :max="MAX_PRINTERS"
  >
    <template #intro>
      Print on a paired 58 mm thermal printer: any card from the Print button on its page, or a
      tabletop helper or token of your own from here.
    </template>
    <template #disabled><PrintersDisabledNotice /></template>
    <template #help><PairingHelp /></template>
    <PrintAssistantButton class="xl:col-span-full" />
    <SlipPicker class="xl:col-span-full" />
    <PrinterCard v-for="printer in printers" :key="printer.id" :printer="printer" />
  </DevicesPage>
</template>
