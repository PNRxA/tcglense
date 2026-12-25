<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { PackageCheck } from '@lucide/vue'
import { Button, buttonVariants } from '@/components/ui/button'
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from '@/components/ui/dialog'
import type { BinderDetail } from '@/lib/api'

// "Fill N gaps" on the owner's linked binder: a callout saying how many of the reserved pockets
// (an import's gaps or ones reserved by hand, alike) the collection can fill right now
// (`summary.fillable_count`, the server's dry run of the fill) with the action, and its
// confirmation — what the fill does and doesn't do. Renders nothing when no gap is fillable (a
// standalone binder's count is 0, even with hand-reserved gaps). The fill itself is the
// caller's (`useBinderReservations().fillAll`). The dialog words the counts as they were when
// it opened: a successful fill updates the binder before the close animation ends, so the live
// count would flash "Fill 0 gaps"; the callout reads the live count.
const props = defineProps<{ binder: BinderDetail; busy?: boolean }>()
const open = defineModel<boolean>('open', { default: false })
const emit = defineEmits<{ confirm: [] }>()

const fillable = computed(() =>
  props.binder.linked ? (props.binder.summary.fillable_count ?? 0) : 0,
)
const reserved = computed(() => props.binder.summary.reserved_count ?? 0)
const left = computed(() => Math.max(reserved.value - fillable.value, 0))

/** `fillable` / `left` as of the dialog's opening — what the dialog words. */
const asked = ref({ fillable: 0, left: 0 })
watch(
  open,
  (isOpen) => {
    if (isOpen) asked.value = { fillable: fillable.value, left: left.value }
  },
  { immediate: true },
)
const plural = (n: number, word: string) => `${n.toLocaleString()} ${word}${n === 1 ? '' : 's'}`
</script>

<template>
  <div
    v-if="fillable > 0"
    class="bg-success/15 mb-4 flex min-[88rem]:flex-1 flex-wrap items-center justify-between gap-x-4 gap-y-2 rounded-md px-3 py-2 text-sm"
    data-testid="binder-fill-gaps"
  >
    <p class="text-foreground flex min-w-0 flex-1 basis-64 items-start gap-2">
      <PackageCheck class="text-success mt-0.5 size-4 shrink-0" aria-hidden="true" />
      <span>
        <strong
          >{{ fillable.toLocaleString() }} of your {{ plural(reserved, 'reserved slot') }}</strong
        >
        can be filled from your collection — {{ fillable === 1 ? "it's" : "they're" }} marked
        <em>In collection</em> on the pages.
      </span>
    </p>
    <Button size="sm" :disabled="busy" @click="open = true">
      <PackageCheck class="size-4" /> Fill {{ plural(fillable, 'gap') }}
    </Button>
  </div>

  <Dialog v-model:open="open">
    <DialogContent class="bg-background w-[min(92vw,28rem)] rounded-xl border p-6 shadow-xl">
      <DialogTitle>Fill {{ plural(asked.fillable, 'gap') }} from your collection?</DialogTitle>
      <DialogDescription class="text-muted-foreground mt-2 space-y-2 text-sm">
        <span class="block">
          Places {{ plural(asked.fillable, 'card') }} you already own — and that aren't already in
          one of your linked binders — into the
          {{ asked.fillable === 1 ? 'slot' : 'slots' }} reserved for
          {{ asked.fillable === 1 ? 'it' : 'them' }}.
        </span>
        <span v-if="asked.left > 0" class="block">
          The other {{ plural(asked.left, 'gap') }} {{ asked.left === 1 ? 'stays' : 'stay' }}
          reserved.
        </span>
        <span class="block">Nothing is added to or removed from your collection.</span>
      </DialogDescription>
      <div class="mt-5 flex justify-end gap-2">
        <DialogClose :class="buttonVariants({ variant: 'ghost' })">Cancel</DialogClose>
        <Button :disabled="busy" @click="emit('confirm')"
          >Fill {{ plural(asked.fillable, 'gap') }}</Button
        >
      </div>
    </DialogContent>
  </Dialog>
</template>
