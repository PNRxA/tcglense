<script setup lang="ts">
import { defineAsyncComponent, ref } from 'vue'
import { Printer } from '@lucide/vue'
import { Button } from '@/components/ui/button'
import { usePrinters } from '@/composables/printerQueries'
import type { PrintableCard } from '@/lib/printer/cardContent'

// "Print" on a card — rendered ONLY for a signed-in user with at least one paired printer
// (`usePrinters().hasPrinters`, which also stays false when the server runs without
// `printers_enabled`, so no printer request is ever made there). Unlike the price-alert
// button it does not advertise itself to everyone: printing needs hardware, so a button most
// visitors could never use would be noise. It sits beside "Set price alert" in the shared
// card-detail body, so it reaches the full page and the browse-grid modal alike. The dialog
// (and the canvas print engine behind it) loads on first open.
defineProps<{ game: string; card: PrintableCard }>()

const PrintCardDialog = defineAsyncComponent(
  () => import('@/components/printers/PrintCardDialog.vue'),
)

const { hasPrinters } = usePrinters()
const open = ref(false)
const opened = ref(false)

function show() {
  opened.value = true
  open.value = true
}
</script>

<template>
  <div v-if="hasPrinters">
    <Button variant="outline" size="sm" type="button" class="w-full" @click="show">
      <Printer class="size-4" />
      Print
    </Button>
    <PrintCardDialog v-if="opened" v-model:open="open" :game="game" :card="card" />
  </div>
</template>
