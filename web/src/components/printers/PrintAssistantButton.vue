<script setup lang="ts">
import { defineAsyncComponent } from 'vue'
import { WandSparkles } from '@lucide/vue'
import { Button } from '@/components/ui/button'
import { usePrintAssistantEntry } from '@/composables/usePrintAssistantEntry'

// `/printers`' way into the print assistant: say what to print in plain words. Renders nothing
// unless the server has it and a printer is paired; the dialog loads on first open.
const PrintAssistantDialog = defineAsyncComponent(
  () => import('@/components/printers/PrintAssistantDialog.vue'),
)

const { available, open, opened, show } = usePrintAssistantEntry()
</script>

<template>
  <div v-if="available" class="flex flex-wrap items-center gap-x-4 gap-y-2">
    <Button type="button" @click="show">
      <WandSparkles class="size-4" />
      Ask for a print
    </Button>
    <p class="text-muted-foreground text-sm">
      Say it in your own words: “two treasures”, “a random human token”.
    </p>
    <PrintAssistantDialog v-if="opened" v-model:open="open" />
  </div>
</template>
