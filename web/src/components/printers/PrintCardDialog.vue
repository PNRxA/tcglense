<script setup lang="ts">
import { computed, watch } from 'vue'
import { Check, LoaderCircle, Printer as PrinterIcon, TriangleAlert } from '@lucide/vue'
import { RouterLink } from 'vue-router'
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from '@/components/ui/dialog'
import { Button, buttonVariants } from '@/components/ui/button'
import { Label } from '@/components/ui/label'
import {
  NumberField,
  NumberFieldContent,
  NumberFieldDecrement,
  NumberFieldIncrement,
  NumberFieldInput,
} from '@/components/ui/number-field'
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select'
import RasterPreview from '@/components/printers/RasterPreview.vue'
import { MAX_PRINT_COPIES } from '@/lib/api'
import { usePrintSubmit } from '@/composables/usePrintCard'
import { usePrintPreviewQuery } from '@/composables/printerQueries'
import { previewErrorMessage } from '@/lib/printers'

// "Print" dialog for one card: printer picker (only with more than one), copies, a 1-bit
// preview of exactly what will print, then queue. Opened by PrintCardButton, which only exists
// for a signed-in user with a paired printer. The server renders both the preview and the
// print (one renderer for the SPA, the API and MCP); the queueing engine is `usePrintCard`.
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

const lengthMm = computed(() => (rendered.value ? Math.round(rendered.value.height / 8) : null))
const canPrint = computed(
  () => Boolean(rendered.value && printer.value) && !submitting.value && !queued.value,
)
// What the queued job says about its render (the preview said the same before printing).
const missingArt = computed(
  () => (queued.value?.render ?? rendered.value?.render)?.missing_art ?? 0,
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

      <form class="mt-4 space-y-4" @submit.prevent="onPrint">
        <div class="grid grid-cols-[1fr_auto] items-end gap-3">
          <div class="min-w-0 space-y-1.5">
            <Label>Printer</Label>
            <Select v-if="printers.length > 1" v-model="selectedId">
              <SelectTrigger aria-label="Printer" class="w-full"><SelectValue /></SelectTrigger>
              <SelectContent>
                <SelectItem v-for="p in printers" :key="p.id" :value="String(p.id)">
                  {{ p.name }}{{ p.online ? '' : ' (offline)' }}
                </SelectItem>
              </SelectContent>
            </Select>
            <p v-else class="truncate py-1.5 text-sm font-medium">
              {{ printer?.name }}
              <span v-if="printer && !printer.online" class="text-muted-foreground font-normal">
                (offline)
              </span>
            </p>
          </div>
          <div class="space-y-1.5">
            <Label for="print-copies">Copies</Label>
            <NumberField
              id="print-copies"
              v-model="copies"
              :min="1"
              :max="MAX_PRINT_COPIES"
              :step="1"
              class="w-32"
            >
              <NumberFieldContent>
                <NumberFieldDecrement />
                <NumberFieldInput aria-label="Copies" />
                <NumberFieldIncrement />
              </NumberFieldContent>
            </NumberField>
          </div>
        </div>

        <p v-if="printer && !printer.online" class="text-muted-foreground text-xs">
          This printer is offline. The job waits in its queue for 10 minutes, then expires.
        </p>

        <!-- Preview: exactly the raster that will be sent. -->
        <div>
          <div v-if="rendering" class="text-muted-foreground flex items-center gap-2 py-8 text-sm">
            <LoaderCircle class="size-4 animate-spin" /> Preparing the print…
          </div>
          <p
            v-else-if="renderError"
            class="text-destructive flex items-start gap-1.5 text-sm"
            role="alert"
          >
            <TriangleAlert class="mt-0.5 size-4 shrink-0" /> {{ renderError }}
          </p>
          <template v-else-if="rendered">
            <RasterPreview :raster="rendered" :label="`Print preview of ${card.name}`" />
            <p class="text-muted-foreground mt-1.5 text-xs">
              About {{ lengthMm }} mm of paper per copy.
              <template v-if="rendered.render.layout === 'compact'">
                Set at a smaller text size to fit one strip.
              </template>
              <template v-if="missingArt > 0">
                The art couldn't be loaded, so it prints without it.
              </template>
            </p>
          </template>
        </div>

        <p
          v-if="submitError"
          class="text-destructive flex items-start gap-1.5 text-sm"
          role="alert"
        >
          <TriangleAlert class="mt-0.5 size-4 shrink-0" /> {{ submitError }}
        </p>
        <p v-if="queued" class="text-success flex items-center gap-2 text-sm" role="status">
          <Check class="size-4" /> Sent to {{ printer?.name ?? 'your printer' }}.
          <RouterLink to="/printers" class="underline underline-offset-2">See the queue</RouterLink>
        </p>

        <div class="flex justify-end gap-2">
          <DialogClose :class="buttonVariants({ variant: 'outline' })" type="button">
            {{ queued ? 'Done' : 'Cancel' }}
          </DialogClose>
          <Button v-if="!queued" type="submit" :disabled="!canPrint">
            <LoaderCircle v-if="submitting" class="size-4 animate-spin" />
            <PrinterIcon v-else class="size-4" />
            Print
          </Button>
        </div>
      </form>
    </DialogContent>
  </Dialog>
</template>
