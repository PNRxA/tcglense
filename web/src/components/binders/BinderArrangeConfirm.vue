<script setup lang="ts">
import { computed } from 'vue'
import { Button, buttonVariants } from '@/components/ui/button'
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from '@/components/ui/dialog'
import type { ArrangeConfirm } from '@/composables/useBinderArrange'
import {
  COMPACT_CONFIRM_DETAIL,
  compactConfirmTitle,
  removeConfirmDetail,
  removeConfirmTitle,
  type SelectionSummary,
} from '@/lib/binderArrange'

// The question before a rearrangement that is hard to take back: removing more than one card
// (with the exact counts, closing up or not) or closing every empty pocket. A linked binder's
// removal says the collection keeps every card — a binder never touches it.
const props = defineProps<{
  confirm: ArrangeConfirm | null
  summary: SelectionSummary
  /** Empty pockets "Close empty pockets" closes. */
  emptyCount: number
  linked: boolean
  busy: boolean
}>()
const emit = defineEmits<{ confirm: []; cancel: [] }>()

const text = computed(() => {
  const c = props.confirm
  if (!c) return null
  if (c.kind === 'compact') {
    return {
      title: compactConfirmTitle(props.emptyCount),
      detail: COMPACT_CONFIRM_DETAIL,
      action: 'Close empty pockets',
    }
  }
  const pockets = props.summary.cards + props.summary.gaps + props.summary.empty
  return {
    title: removeConfirmTitle(props.summary) ?? 'Remove the selection?',
    detail: removeConfirmDetail(c.closeUp, pockets, props.linked),
    action: c.closeUp ? 'Remove & close up' : 'Remove',
  }
})
</script>

<template>
  <Dialog :open="!!confirm" @update:open="(o: boolean) => !o && emit('cancel')">
    <DialogContent class="bg-background w-[min(92vw,26rem)] rounded-xl border p-6 shadow-xl">
      <template v-if="text">
        <DialogTitle>{{ text.title }}</DialogTitle>
        <DialogDescription class="text-muted-foreground mt-1 text-sm">
          {{ text.detail }}
        </DialogDescription>
        <div class="mt-5 flex justify-end gap-2">
          <DialogClose :class="buttonVariants({ variant: 'ghost' })">Cancel</DialogClose>
          <Button
            :variant="confirm?.kind === 'remove' ? 'destructive' : 'default'"
            :disabled="busy"
            @click="emit('confirm')"
          >
            {{ text.action }}
          </Button>
        </div>
      </template>
    </DialogContent>
  </Dialog>
</template>
