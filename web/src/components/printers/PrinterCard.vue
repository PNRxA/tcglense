<script setup lang="ts">
import { computed } from 'vue'
import { Check, LoaderCircle, Printer as PrinterIcon } from '@lucide/vue'
import { Button } from '@/components/ui/button'
import DeviceCard from '@/components/devices/DeviceCard.vue'
import PrintJobList from '@/components/printers/PrintJobList.vue'
import type { Printer } from '@/lib/api'
import { devicePresence } from '@/lib/devices'
import { useRenamePrinterMutation, useUnpairPrinterMutation } from '@/composables/printerQueries'
import { useTestPrint } from '@/composables/usePrintCard'

// One paired printer on `/printers`: the shared device card (rename, unpair) plus a test print
// and its recent jobs.
const props = defineProps<{ printer: Printer }>()

const presence = computed(() => devicePresence(props.printer))
const rename = useRenamePrinterMutation()
const unpair = useUnpairPrinterMutation()

const test = useTestPrint()
const testSent = computed(() => test.sentTo.value === props.printer.id)
</script>

<template>
  <DeviceCard
    :device="printer"
    noun="printer"
    :chip="presence"
    :detail="presence.detail"
    :rename="rename"
    rename-note="The name shows in the print dialog and on this page."
    :unpair="unpair"
    unpair-note="It stops receiving prints immediately and anything still in its queue is dropped."
  >
    <template #actions>
      <Button
        variant="outline"
        size="sm"
        type="button"
        :disabled="test.sending.value"
        @click="test.send(printer)"
      >
        <LoaderCircle v-if="test.sending.value" class="size-4 animate-spin" />
        <Check v-else-if="testSent" class="size-4" />
        <PrinterIcon v-else class="size-4" />
        {{ testSent ? 'Test print queued' : 'Test print' }}
      </Button>
    </template>
    <p v-if="test.error.value" class="text-destructive text-sm" role="alert">
      {{ test.error.value }}
    </p>

    <PrintJobList :printer-id="printer.id" />
  </DeviceCard>
</template>
