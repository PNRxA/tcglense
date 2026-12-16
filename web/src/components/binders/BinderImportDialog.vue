<script setup lang="ts">
import { computed, watch } from 'vue'
import { Button, buttonVariants } from '@/components/ui/button'
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from '@/components/ui/dialog'
import BinderImportConsent from '@/components/binders/BinderImportConsent.vue'
import BinderImportFields from '@/components/binders/BinderImportFields.vue'
import { useImportBinderMutation } from '@/composables/binderQueries'
import { useBinderImport } from '@/composables/useBinderImport'
import type { BinderDetail, ImportBinderResponse } from '@/lib/api'

// "Import set or product" on an existing binder: the shared fields over the import engine, the
// collection yes when it applies, and on success the answer handed up (the view turns to the
// page the import starts on).
const props = defineProps<{ game: string; binder: BinderDetail }>()
const open = defineModel<boolean>('open', { default: false })
const emit = defineEmits<{ imported: [result: ImportBinderResponse] }>()

const mutation = useImportBinderMutation()
const engine = useBinderImport({
  game: computed(() => props.game),
  target: computed(() => ({
    binderId: props.binder.id,
    linked: props.binder.linked,
    rows: props.binder.rows,
    cols: props.binder.cols,
    empty: props.binder.slots.length === 0 && props.binder.reserved.length === 0,
  })),
  active: open,
  send: (body) => mutation.mutateAsync({ game: props.game, binderId: props.binder.id, body }),
})
watch(open, (isOpen) => {
  if (isOpen) engine.reset()
})

const empty = computed(() => props.binder.slots.length === 0 && props.binder.reserved.length === 0)
// Nothing goes out on a dry run that isn't the live form's yet (mid-debounce or fetching).
const blocked = computed(
  () =>
    !engine.spec.value ||
    engine.previewPending.value ||
    engine.summary.value?.tone === 'error' ||
    !!engine.previewError.value,
)

function finish(result: ImportBinderResponse | null) {
  if (!result) return
  open.value = false
  emit('imported', result)
}
async function submit() {
  finish(await engine.submit())
}
async function confirmAdd() {
  finish(await engine.confirmAdd())
}
</script>

<template>
  <Dialog v-model:open="open">
    <DialogContent
      class="bg-background max-h-[92vh] w-[min(94vw,36rem)] overflow-y-auto rounded-xl border p-6 shadow-xl"
    >
      <DialogTitle>Import a set or product</DialogTitle>
      <DialogDescription>
        Fill {{ binder.name }} from a set or a sealed product’s fixed contents, in order.
      </DialogDescription>

      <form class="mt-4 space-y-4" @submit.prevent="submit">
        <BinderImportFields
          v-model:form="engine.form.value"
          :game="game"
          :linked="binder.linked"
          :show-start="!empty"
          :gaps="engine.gaps.value"
          :summary="engine.summary.value"
          :preview-pending="engine.previewPending.value"
          :preview-error="engine.previewError.value"
        />

        <BinderImportConsent
          v-if="engine.confirm.value"
          :count="engine.confirm.value.count"
          :pending="engine.pending.value || engine.previewPending.value"
          @confirm="confirmAdd"
          @cancel="engine.cancelConfirm()"
        />
        <p v-if="engine.error.value" class="text-destructive text-sm" aria-live="polite">
          {{ engine.error.value }}
        </p>

        <div class="flex justify-end gap-2">
          <DialogClose :class="buttonVariants({ variant: 'ghost' })">Cancel</DialogClose>
          <Button
            type="submit"
            :disabled="blocked || engine.pending.value || !!engine.confirm.value"
          >
            {{ engine.pending.value ? 'Importing…' : 'Import' }}
          </Button>
        </div>
      </form>
    </DialogContent>
  </Dialog>
</template>
