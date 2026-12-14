<script setup lang="ts">
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogTitle } from '@/components/ui/dialog'
import type { PlayZoneVerbsApi } from '@/composables/usePlayZoneVerbs'

// The one confirm every whole-zone verb goes through (`usePlayZoneVerbs`): what it does, to how
// many cards, and that there is no undo — then the verb's own word on the button.
defineProps<{ engine: PlayZoneVerbsApi }>()
</script>

<template>
  <Dialog
    :open="engine.pending.value !== null"
    @update:open="(value: boolean) => !value && engine.cancel()"
  >
    <DialogContent
      class="bg-background w-[min(92vw,24rem)] rounded-xl border p-6 shadow-xl"
      data-play-dialog="zone-verb"
    >
      <DialogTitle>{{ engine.pending.value?.label }}?</DialogTitle>
      <DialogDescription>{{ engine.pendingText.value }} There's no undo.</DialogDescription>
      <div class="mt-5 flex justify-end gap-2">
        <Button variant="outline" @click="engine.cancel()">Cancel</Button>
        <Button variant="destructive" data-play-confirm="zone-verb" @click="engine.confirm()">
          {{ engine.pending.value?.label }}
        </Button>
      </div>
    </DialogContent>
  </Dialog>
</template>
