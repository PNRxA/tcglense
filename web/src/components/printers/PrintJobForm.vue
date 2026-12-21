<script setup lang="ts">
import { computed, useId } from 'vue'
import { Check, LoaderCircle, Printer as PrinterIcon, TriangleAlert } from '@lucide/vue'
import { RouterLink } from 'vue-router'
import { DialogClose } from '@/components/ui/dialog'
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
import {
  MAX_PRINT_COPIES,
  type PrintCardResponse,
  type PrintPreview,
  type Printer,
} from '@/lib/api'

// The body every print dialog shares (a card, a tabletop slip): anything the dialog adds above
// (the default slot — the custom token's fields), the printer picker (only with more than
// one), copies, the 1-bit preview of exactly what will print, then queue and "Sent to …".
// Presentational: the engine is `usePrintQueue` (+ the dialog's preview query), and `print`
// is emitted only for a submit the parent's own guard then re-checks.
const props = defineProps<{
  printers: Printer[]
  printer: Printer | null
  /** The server's render, or null before the first one. */
  rendered: PrintPreview | null
  /** No render to show yet, one on its way. */
  rendering: boolean
  /** A render is shown but a newer one is on its way (it is dimmed meanwhile). */
  refreshing?: boolean
  renderError: string | null
  /** What the preview area says when there is nothing to render yet. */
  emptyHint?: string | null
  previewLabel: string
  queued: PrintCardResponse | null
  submitError: string | null
  submitting: boolean
  canPrint: boolean
  /** Drop "See the queue" (a dialog opened from the queue's own page). */
  hideQueueLink?: boolean
}>()
const selectedId = defineModel<string>('selectedId', { required: true })
const copies = defineModel<number>('copies', { required: true })
const emit = defineEmits<{ print: [] }>()

const copiesId = useId()
const lengthMm = computed(() => (props.rendered ? Math.round(props.rendered.height / 8) : null))
// What the queued job says about its render (the preview said the same before printing).
const missingArt = computed(
  () => (props.queued?.render ?? props.rendered?.render)?.missing_art ?? 0,
)
</script>

<template>
  <!-- Enter in a text field submits the form even after the Print button is gone (a queued
       job), so the parent's handler re-checks; the button's state is not the guard. -->
  <form class="mt-4 space-y-4" @submit.prevent="emit('print')">
    <slot />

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
        <!-- As tall as the Copies field beside it, so the two labels share a baseline. -->
        <p v-else class="h-9 truncate text-sm leading-9 font-medium">
          {{ printer?.name }}
          <span v-if="printer && !printer.online" class="text-muted-foreground font-normal">
            (offline)
          </span>
        </p>
      </div>
      <div class="space-y-1.5">
        <Label :for="copiesId">Copies</Label>
        <NumberField
          :id="copiesId"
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
    <!-- Not a live region: it would re-read the raster's label after every typing pause. The
         refusal below is an alert on its own. -->
    <div>
      <p v-if="renderError" class="text-destructive flex items-start gap-1.5 text-sm" role="alert">
        <TriangleAlert class="mt-0.5 size-4 shrink-0" /> {{ renderError }}
      </p>
      <template v-else-if="rendered">
        <div class="relative" :aria-busy="refreshing">
          <RasterPreview
            :raster="rendered"
            :label="previewLabel"
            class="transition-opacity"
            :class="refreshing ? 'opacity-60' : ''"
          />
          <LoaderCircle
            v-if="refreshing"
            class="text-muted-foreground absolute top-3 right-3 size-4 animate-spin"
            aria-hidden="true"
          />
        </div>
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
      <div v-else-if="rendering" class="text-muted-foreground flex items-center gap-2 py-8 text-sm">
        <LoaderCircle class="size-4 animate-spin" /> Preparing the print…
      </div>
      <p
        v-else-if="emptyHint"
        class="text-muted-foreground rounded-md border border-dashed px-3 py-8 text-center text-sm"
      >
        {{ emptyHint }}
      </p>
    </div>

    <p v-if="submitError" class="text-destructive flex items-start gap-1.5 text-sm" role="alert">
      <TriangleAlert class="mt-0.5 size-4 shrink-0" /> {{ submitError }}
    </p>
    <p v-if="queued" class="text-success flex items-center gap-2 text-sm" role="status">
      <Check class="size-4" /> Sent to {{ printer?.name ?? 'your printer' }}.
      <RouterLink v-if="!hideQueueLink" to="/printers" class="underline underline-offset-2"
        >See the queue</RouterLink
      >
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
</template>
