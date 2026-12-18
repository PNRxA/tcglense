<script setup lang="ts">
import { computed, ref } from 'vue'
import { Check, LoaderCircle, Pencil, Printer as PrinterIcon, Trash2 } from '@lucide/vue'
import { Button } from '@/components/ui/button'
import PrintJobList from '@/components/printers/PrintJobList.vue'
import PrinterRenameDialog from '@/components/printers/PrinterRenameDialog.vue'
import PrinterUnpairDialog from '@/components/printers/PrinterUnpairDialog.vue'
import type { Printer } from '@/lib/api'
import { printerModelLine, printerPresence } from '@/lib/printers'
import { useTestPrint } from '@/composables/usePrintCard'

// One paired printer on `/printers`: name, model/firmware, online / last seen, the actions
// (test print, rename, unpair) and its recent jobs.
const props = defineProps<{ printer: Printer }>()

const presence = computed(() => printerPresence(props.printer))
const modelLine = computed(() => printerModelLine(props.printer))

const test = useTestPrint()
const testSent = computed(() => test.sentTo.value === props.printer.id)
const renameOpen = ref(false)
const unpairOpen = ref(false)
</script>

<template>
  <section class="bg-card space-y-4 rounded-xl border p-4 shadow-sm">
    <div class="flex flex-wrap items-start justify-between gap-3">
      <div class="min-w-0">
        <div class="flex flex-wrap items-center gap-2">
          <h2 class="truncate text-lg font-semibold">{{ printer.name }}</h2>
          <span
            class="inline-flex items-center rounded-md px-1.5 py-0.5 text-xs font-medium"
            :class="presence.classes"
          >
            {{ presence.label }}
          </span>
        </div>
        <p class="text-muted-foreground mt-0.5 text-xs">
          <template v-if="modelLine">{{ modelLine }}</template>
          <template v-if="modelLine && presence.detail"> · </template>
          <template v-if="presence.detail">{{ presence.detail }}</template>
        </p>
      </div>
      <div class="flex flex-wrap gap-1">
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
        <Button variant="ghost" size="sm" type="button" @click="renameOpen = true">
          <Pencil class="size-4" /> Rename
        </Button>
        <Button
          variant="ghost"
          size="sm"
          type="button"
          class="text-muted-foreground hover:text-destructive"
          @click="unpairOpen = true"
        >
          <Trash2 class="size-4" /> Unpair
        </Button>
      </div>
    </div>
    <p v-if="test.error.value" class="text-destructive text-sm" role="alert">
      {{ test.error.value }}
    </p>

    <PrintJobList :printer-id="printer.id" />

    <PrinterRenameDialog v-model:open="renameOpen" :printer="printer" />
    <PrinterUnpairDialog v-model:open="unpairOpen" :printer="printer" />
  </section>
</template>
