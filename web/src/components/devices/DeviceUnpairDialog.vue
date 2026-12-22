<script setup lang="ts">
import { ref, watch } from 'vue'
import { LoaderCircle } from '@lucide/vue'
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from '@/components/ui/dialog'
import { Button, buttonVariants } from '@/components/ui/button'
import { ApiError } from '@/lib/api'
import type { UnpairDeviceMutation } from '@/composables/pairedDeviceQueries'

// Unpair a paired device of any kind, after saying what that loses (`note`).
const props = defineProps<{
  device: { id: number; name: string }
  noun: string
  /** What unpairing does ("It loses access to your games immediately…"). */
  note: string
  unpair: UnpairDeviceMutation
}>()
const open = defineModel<boolean>('open', { default: false })

const error = ref<string | null>(null)
// Held separately so the text stays stable while the dialog animates out after the list
// refetch has dropped the device.
const name = ref(props.device.name)

watch(open, (isOpen) => {
  if (isOpen) {
    name.value = props.device.name
    error.value = null
  }
})

async function confirmUnpair() {
  error.value = null
  try {
    await props.unpair.mutateAsync(props.device.id)
    open.value = false
  } catch (err) {
    error.value = err instanceof ApiError ? err.message : `Could not unpair the ${props.noun}.`
  }
}
</script>

<template>
  <Dialog v-model:open="open">
    <DialogContent class="bg-background w-[min(92vw,26rem)] rounded-xl border p-6 shadow-xl">
      <DialogTitle class="text-lg font-semibold">Unpair “{{ name }}”?</DialogTitle>
      <DialogDescription class="text-muted-foreground mt-2 text-sm">
        {{ note }} To use it again, pair it with a new code.
      </DialogDescription>
      <p v-if="error" class="text-destructive mt-3 text-sm" role="alert">{{ error }}</p>
      <div class="mt-5 flex justify-end gap-2">
        <DialogClose :class="buttonVariants({ variant: 'outline' })" type="button">
          Cancel
        </DialogClose>
        <Button
          variant="destructive"
          type="button"
          :disabled="unpair.isPending.value"
          @click="confirmUnpair"
        >
          <LoaderCircle v-if="unpair.isPending.value" class="size-4 animate-spin" />
          Unpair
        </Button>
      </div>
    </DialogContent>
  </Dialog>
</template>
