<script setup lang="ts">
import { Button } from '@/components/ui/button'
import type { PendingPlacement } from '@/composables/useBinderPlacement'

// A linked binder's placement consent (`useBinderPlacement`'s `confirm`): the copy isn't
// covered by the collection, and nothing joins it without this explicit yes. The add-cards
// picker and a reserved pocket's "Place this card" share it.
defineProps<{ pending: PendingPlacement; busy?: boolean }>()
const emit = defineEmits<{ confirm: []; cancel: [] }>()
</script>

<template>
  <div
    class="border-warning/50 bg-warning/10 rounded-lg border p-4"
    role="alertdialog"
    aria-labelledby="binder-confirm-title"
  >
    <p id="binder-confirm-title" class="text-sm">
      <strong>{{ pending.card.name }}</strong> isn't in your collection (or all your copies are
      already in binders). Add it to this binder
      <strong>and add 1 {{ pending.foil ? 'foil ' : '' }}copy to your collection</strong>?
    </p>
    <div class="mt-3 flex flex-wrap justify-end gap-2">
      <Button variant="ghost" size="sm" @click="emit('cancel')">Cancel</Button>
      <Button size="sm" :disabled="busy" @click="emit('confirm')">
        Add to binder and collection
      </Button>
    </div>
  </div>
</template>
