<script setup lang="ts">
import { computed, watch } from 'vue'
import { Printer as PrinterIcon } from '@lucide/vue'
import { Dialog, DialogContent, DialogDescription, DialogTitle } from '@/components/ui/dialog'
import PrintJobForm from '@/components/printers/PrintJobForm.vue'
import { usePrintSubmit } from '@/composables/usePrintCard'
import { usePrintPreviewQuery } from '@/composables/printerQueries'
import { previewErrorMessage } from '@/lib/printers'

// "Print" dialog for one card: printer picker (only with more than one), copies, a 1-bit
// preview of exactly what will print, then queue. Opened by PrintCardButton, which only exists
// for a signed-in user with a paired printer. The server renders both the preview and the
// print (one renderer for the SPA, the API and MCP); the queueing engine is `usePrintCard`,
// the body is the shared `PrintJobForm` (the slip dialog's too).
const props = defineProps<{ game: string; card: { id: string; name: string } }>()
const open = defineModel<boolean>('open', { default: false })

const preview = usePrintPreviewQuery(
  () => props.game,
  () => props.card.id,
  open,
)
const rendered = computed(() => preview.data.value ?? null)
const rendering = computed(() => preview.isPending.value && preview.fetchStatus.value !== 'idle')
const renderError = computed(() =>
  preview.error.value ? previewErrorMessage(preview.error.value) : null,
)
const { printers, printer, selectedId, copies, queued, submitError, submitting, submit, reset } =
  usePrintSubmit()

watch(open, (isOpen) => {
  if (isOpen) reset()
})

const canPrint = computed(
  () => Boolean(rendered.value && printer.value) && !submitting.value && !queued.value,
)

// Enter in the Copies field submits the form even after the Print button is gone (a queued
// job), so the guard lives here and in `submit`, not on the button alone.
function onPrint() {
  if (canPrint.value) void submit(props.game, props.card.id)
}
</script>

<template>
  <Dialog v-model:open="open">
    <DialogContent
      class="bg-background max-h-[90vh] w-[min(92vw,30rem)] overflow-y-auto rounded-xl border p-6 shadow-xl"
    >
      <DialogTitle class="flex items-center gap-2 text-lg font-semibold">
        <PrinterIcon class="size-5" /> Print
      </DialogTitle>
      <DialogDescription class="text-muted-foreground mt-1 text-sm">
        Send <span class="text-foreground font-medium">{{ card.name }}</span> to your thermal
        printer.
      </DialogDescription>

      <PrintJobForm
        v-model:selected-id="selectedId"
        v-model:copies="copies"
        :printers="printers"
        :printer="printer"
        :rendered="rendered"
        :rendering="rendering"
        :render-error="renderError"
        :preview-label="`Print preview of ${card.name}`"
        :queued="queued"
        :submit-error="submitError"
        :submitting="submitting"
        :can-print="canPrint"
        @print="onPrint"
      />
    </DialogContent>
  </Dialog>
</template>
