<script setup lang="ts">
import { computed } from 'vue'
import { Button } from '@/components/ui/button'

// The import's collection yes (`useBinderImport`'s `confirm`): a linked binder taking a whole
// set or product needs copies the collection lacks, and nothing joins the collection without
// this explicit answer.
const props = defineProps<{
  /** How many copies would be added, when the dry run said; null = not known. */
  count: number | null
  pending?: boolean
}>()
const emit = defineEmits<{ confirm: []; cancel: [] }>()

const what = computed(() =>
  props.count == null
    ? 'the cards your collection lacks'
    : `${props.count.toLocaleString()} card${props.count === 1 ? '' : 's'}`,
)
</script>

<template>
  <div
    class="border-warning/50 bg-warning/10 rounded-lg border p-4"
    role="alertdialog"
    aria-labelledby="binder-import-confirm-title"
    aria-describedby="binder-import-confirm-body"
  >
    <p id="binder-import-confirm-title" class="text-sm font-semibold">
      Add {{ what }} to your collection?
    </p>
    <p id="binder-import-confirm-body" class="text-muted-foreground mt-1 text-sm">
      This binder is linked to your collection, so every card in it is a copy you own. Importing the
      whole list adds the copies you don’t have (or that are already in other binders) to your
      collection.
    </p>
    <div class="mt-3 flex flex-wrap justify-end gap-2">
      <Button type="button" variant="ghost" size="sm" @click="emit('cancel')">Cancel</Button>
      <Button type="button" size="sm" :disabled="pending" @click="emit('confirm')">
        Import and add to collection
      </Button>
    </div>
  </div>
</template>
