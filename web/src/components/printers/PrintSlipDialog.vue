<script setup lang="ts">
import { computed, toRef, useTemplateRef } from 'vue'
import { Printer as PrinterIcon } from '@lucide/vue'
import { Dialog, DialogContent, DialogDescription, DialogTitle } from '@/components/ui/dialog'
import CustomSlipFields from '@/components/printers/CustomSlipFields.vue'
import PrintJobForm from '@/components/printers/PrintJobForm.vue'
import { usePrintSlip } from '@/composables/usePrintSlip'
import type { CustomSlipLimits } from '@/lib/api'
import type { SlipChoice } from '@/lib/printerSlips'

// "Print" dialog for a slip, which is not a catalog card's own print: one tabletop helper (its preview, then
// print) or a custom token (the form, a live preview as it is typed, then print). Opened from
// the `/printers` page's `SlipPicker`. The server renders the preview and the print; the
// engine is `usePrintSlip`, the body the shared `PrintJobForm` (the card dialog's too).
const props = defineProps<{ choice: SlipChoice | null; limits: CustomSlipLimits }>()
const open = defineModel<boolean>('open', { default: false })

const slip = usePrintSlip(toRef(props, 'choice'), open, toRef(props, 'limits'))
const { form } = slip

const title = computed(() =>
  props.choice?.kind === 'helper' ? props.choice.helper.name : 'a custom token',
)
// What the preview area says while the form can't be previewed (the field issues sit by
// their fields; a missing name isn't an error, just the next step).
const emptyHint = computed(() => {
  if (!slip.isCustom.value || slip.liveSpec.value) return null
  if (form.issues.value.name) return `${form.issues.value.name} The preview appears here.`
  return 'Fix the field marked above to see the preview.'
})

// The custom token opens on its name (a helper keeps the dialog's default, its first control).
// On a touch screen the panel itself takes focus instead, so the keyboard doesn't cover the
// preview before the user has looked at it.
const fields = useTemplateRef<{ focusName: () => void }>('fields')
function focusOnOpen(event: Event) {
  if (!slip.isCustom.value || !fields.value) return
  event.preventDefault()
  const coarse = window.matchMedia?.('(pointer: coarse)').matches ?? false
  if (coarse) (event.currentTarget as HTMLElement | null)?.focus()
  else fields.value.focusName()
}
</script>

<template>
  <Dialog v-model:open="open">
    <!-- The custom token's panel grows as its preview arrives and changes; pinned at the top,
         it grows downward instead of re-centring the fields under the user's cursor. -->
    <DialogContent
      :anchor="slip.isCustom.value ? 'top' : 'center'"
      class="bg-background max-h-[90vh] w-[min(92vw,30rem)] overflow-y-auto rounded-xl border p-6 shadow-xl"
      @open-auto-focus="focusOnOpen"
    >
      <DialogTitle class="flex items-center gap-2 text-lg font-semibold">
        <PrinterIcon class="size-5" /> Print {{ title }}
      </DialogTitle>
      <DialogDescription class="text-muted-foreground mt-1 text-sm">
        <template v-if="choice?.kind === 'helper'">{{ choice.helper.summary }}</template>
        <template v-else>
          A token of your own — a creature with its power and toughness, or a copy of a card — with
          any card’s art if you like.
        </template>
      </DialogDescription>

      <PrintJobForm
        v-model:selected-id="slip.selectedId.value"
        v-model:copies="slip.copies.value"
        :printers="slip.printers.value"
        :printer="slip.printer.value"
        :rendered="slip.rendered.value"
        :rendering="slip.rendering.value"
        :refreshing="slip.refreshing.value"
        :render-error="slip.renderError.value"
        :empty-hint="emptyHint"
        :preview-label="`Print preview of ${title}`"
        :queued="slip.queued.value"
        :submit-error="slip.submitError.value"
        :submitting="slip.submitting.value"
        :can-print="slip.canPrint.value"
        hide-queue-link
        @print="slip.print"
      >
        <CustomSlipFields
          v-if="slip.isCustom.value"
          ref="fields"
          v-model:draft="form.draft.value"
          v-model:mode="form.mode.value"
          :limits="limits"
          :issues="form.issues.value"
          :disabled="slip.locked.value"
        />
      </PrintJobForm>
    </DialogContent>
  </Dialog>
</template>
