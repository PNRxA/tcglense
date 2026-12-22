<script setup lang="ts">
import { Switch } from '@/components/ui/switch'
import { useScanPreferencesStore } from '@/stores/scanPreferences'

// How the scan page behaves, remembered on this device. Hands-free applies at every width.
// Auto-scroll only means something on the single-column layout (on lg+ the camera and the review
// are side by side) and hands-free scanning never scrolls to the review, so it steps aside there.
defineProps<{
  /** The camera is live: below lg give it the height, down to one short row. */
  compact?: boolean
}>()

const prefs = useScanPreferencesStore()
</script>

<template>
  <!-- `flow-root` keeps the compact row's negative margins inside: its 44px touch height then
       overlaps the space around it instead of taking it from the camera. -->
  <div class="flow-root">
    <div
      class="flex gap-x-6 gap-y-1"
      :class="compact ? 'max-lg:-my-2.5' : 'flex-col sm:flex-row sm:flex-wrap'"
    >
      <div class="flex min-h-11 items-center gap-2 lg:min-h-0">
        <Switch
          id="scan-hands-free"
          :checked="prefs.handsFree"
          aria-label="Hands-free scanning"
          aria-describedby="scan-hands-free-help"
          @update:checked="prefs.setHandsFree"
        />
        <label for="scan-hands-free" class="cursor-pointer text-sm select-none">
          Hands-free
          <span
            id="scan-hands-free-help"
            class="text-muted-foreground block text-xs"
            :class="{ 'max-lg:hidden': compact }"
          >
            Scans each card you hold still. Lift one away before showing the next, so a second copy
            counts.
          </span>
        </label>
      </div>
      <div v-if="!prefs.handsFree" class="flex min-h-11 items-center gap-2 lg:hidden">
        <Switch
          id="scan-auto-scroll"
          :checked="prefs.autoScrollToReview"
          aria-label="Auto-scroll between camera and review"
          @update:checked="prefs.setAutoScrollToReview"
        />
        <label for="scan-auto-scroll" class="cursor-pointer text-sm select-none">
          Auto-scroll<span :class="{ 'max-lg:hidden': compact }"> between camera and review</span>
        </label>
      </div>
    </div>
  </div>
</template>
