<script setup lang="ts">
import { Button, buttonVariants } from '@/components/ui/button'
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from '@/components/ui/dialog'

// The one confirm prompt the league pages use (delete a match, delete the league) — the deck
// page's destructive-dialog markup, once, so every prompt reads and behaves the same.
const open = defineModel<boolean>('open', { required: true })

defineProps<{
  title: string
  description: string
  confirmLabel: string
  busy?: boolean
  error?: string | null
}>()

const emit = defineEmits<{ confirm: [] }>()
</script>

<template>
  <Dialog v-model:open="open">
    <DialogContent class="bg-background w-[min(92vw,26rem)] rounded-xl border p-6 shadow-xl">
      <DialogTitle>{{ title }}</DialogTitle>
      <DialogDescription class="mt-2">{{ description }}</DialogDescription>
      <p v-if="error" class="text-destructive mt-3 text-sm" role="alert">{{ error }}</p>
      <div class="mt-4 flex justify-end gap-2">
        <DialogClose :class="buttonVariants({ variant: 'ghost' })" :disabled="busy">
          Cancel
        </DialogClose>
        <Button variant="destructive" :disabled="busy" @click="emit('confirm')">
          {{ confirmLabel }}
        </Button>
      </div>
    </DialogContent>
  </Dialog>
</template>
