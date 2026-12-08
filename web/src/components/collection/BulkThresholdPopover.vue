<script setup lang="ts">
import { Settings } from '@lucide/vue'
import { Button } from '@/components/ui/button'
import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover'
import BulkThresholdField from '@/components/shared/BulkThresholdField.vue'

// The in-place bulk-threshold control beside the collection landing's "Bulk value" stats: a
// small ghost cog (sized to sit inside the stat's uppercase label without growing the row)
// opening a popover with the same shared field the settings page renders. The field commits a
// burst of steps to the store once, after a short quiet window (and at once when the popover
// closes); that write re-keys the collection value queries, which keep their previous data
// across a threshold-only key change (`holdingQueries.ts`), so the stat updates in place while
// the popover stays open.
</script>

<template>
  <Popover>
    <PopoverTrigger as-child>
      <!-- `-my-1` cancels the 24px button's overflow past the 16px label line. -->
      <Button
        variant="ghost"
        size="icon-sm"
        class="text-muted-foreground hover:text-foreground -my-1 size-6"
        aria-label="Change bulk threshold"
        title="Change bulk threshold"
      >
        <Settings class="size-3.5" />
      </Button>
    </PopoverTrigger>
    <PopoverContent align="start" class="w-72 space-y-3">
      <div class="space-y-1">
        <h3 class="text-sm font-medium">Bulk threshold (USD)</h3>
        <p class="text-muted-foreground text-xs">
          Cards worth less than this count as “bulk” in your collection's value. Measured in US
          dollars, like catalog prices, and saved on this device — the same setting as in Settings.
        </p>
      </div>
      <BulkThresholdField />
    </PopoverContent>
  </Popover>
</template>
