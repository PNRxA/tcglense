<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { LoaderCircle } from '@lucide/vue'
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from '@/components/ui/dialog'
import { Button, buttonVariants } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { ApiError, type Printer } from '@/lib/api'
import { useRenamePrinterMutation } from '@/composables/printerQueries'
import { MAX_PRINTER_NAME } from '@/composables/usePrinterPairing'

const props = defineProps<{ printer: Printer }>()
const open = defineModel<boolean>('open', { default: false })

const rename = useRenamePrinterMutation()
const name = ref('')
const error = ref<string | null>(null)

watch(open, (isOpen) => {
  if (isOpen) {
    name.value = props.printer.name
    error.value = null
  }
})

const trimmed = computed(() => name.value.trim())
const canSave = computed(
  () =>
    trimmed.value.length > 0 &&
    trimmed.value.length <= MAX_PRINTER_NAME &&
    trimmed.value !== props.printer.name &&
    !rename.isPending.value,
)

async function save() {
  if (!canSave.value) return
  error.value = null
  try {
    await rename.mutateAsync({ id: props.printer.id, name: trimmed.value })
    open.value = false
  } catch (err) {
    error.value = err instanceof ApiError ? err.message : 'Could not rename the printer.'
  }
}
</script>

<template>
  <Dialog v-model:open="open">
    <DialogContent class="bg-background w-[min(92vw,26rem)] rounded-xl border p-6 shadow-xl">
      <DialogTitle class="text-lg font-semibold">Rename printer</DialogTitle>
      <DialogDescription class="text-muted-foreground mt-1 text-sm">
        The name shows in the print dialog and on this page.
      </DialogDescription>
      <form class="mt-4 space-y-4" @submit.prevent="save">
        <div class="space-y-1.5">
          <Label :for="`printer-name-${printer.id}`">Name</Label>
          <Input
            :id="`printer-name-${printer.id}`"
            v-model="name"
            :maxlength="MAX_PRINTER_NAME"
            autocomplete="off"
          />
        </div>
        <p v-if="error" class="text-destructive text-sm" role="alert">{{ error }}</p>
        <div class="flex justify-end gap-2">
          <DialogClose :class="buttonVariants({ variant: 'outline' })" type="button">
            Cancel
          </DialogClose>
          <Button type="submit" :disabled="!canSave">
            <LoaderCircle v-if="rename.isPending.value" class="size-4 animate-spin" />
            Save
          </Button>
        </div>
      </form>
    </DialogContent>
  </Dialog>
</template>
