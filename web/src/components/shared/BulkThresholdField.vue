<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from 'vue'
import {
  NumberField,
  NumberFieldContent,
  NumberFieldDecrement,
  NumberFieldIncrement,
  NumberFieldInput,
} from '@/components/ui/number-field'
import {
  MAX_BULK_THRESHOLD_CENTS,
  MIN_BULK_THRESHOLD_CENTS,
  centsToDollars,
  dollarsToCents,
} from '@/lib/bulkThreshold'
import { useBulkThresholdStore } from '@/stores/bulkThreshold'

// The one bulk-threshold control for the per-device preference store: the settings page's
// "Bulk threshold (USD)" card and the collection landing's in-place cog popover both render
// it, so the step, bounds, USD formatting and accessible name live here once. The field edits
// dollars; the store holds whole cents — the round trip goes through the bulk-threshold
// helpers so a cleared / sub-cent / out-of-range entry always resolves to a valid, clamped
// cents value.
//
// Edits land in a local draft (so the shown value follows every step instantly) and reach the
// store only after a short quiet window. The collection value queries key on the store, so an
// undebounced write would fire a summary + sets (+ breakdown, whose Analytics rate class is
// tight) request per step — and a held stepper or arrow key repeats every ~60 ms. A pending
// edit is flushed on unmount (closing the popover or leaving Settings), so it's never lost;
// a store change from elsewhere (the other cog, Settings, another tab) replaces the draft.
const COMMIT_DELAY_MS = 350

const bulkThreshold = useBulkThresholdStore()
const draftCents = ref(bulkThreshold.cents)
let commitTimer: ReturnType<typeof setTimeout> | undefined

function cancelCommit() {
  if (commitTimer === undefined) return
  clearTimeout(commitTimer)
  commitTimer = undefined
}

function commit() {
  cancelCommit()
  if (draftCents.value !== bulkThreshold.cents) bulkThreshold.setCents(draftCents.value)
}

const thresholdDollars = computed({
  get: () => centsToDollars(draftCents.value),
  set: (dollars: number) => {
    draftCents.value = dollarsToCents(dollars)
    cancelCommit()
    commitTimer = setTimeout(commit, COMMIT_DELAY_MS)
  },
})

watch(
  () => bulkThreshold.cents,
  (cents) => {
    cancelCommit()
    draftCents.value = cents
  },
)

onBeforeUnmount(commit)

const minDollars = centsToDollars(MIN_BULK_THRESHOLD_CENTS)
const maxDollars = centsToDollars(MAX_BULK_THRESHOLD_CENTS)
</script>

<template>
  <NumberField
    v-model="thresholdDollars"
    :min="minDollars"
    :max="maxDollars"
    :step="0.25"
    :step-snapping="false"
    :format-options="{
      style: 'currency',
      currency: 'USD',
      currencyDisplay: 'code',
    }"
    class="max-w-[12rem]"
  >
    <NumberFieldContent>
      <NumberFieldDecrement />
      <NumberFieldInput aria-label="Bulk threshold in US dollars" />
      <NumberFieldIncrement />
    </NumberFieldContent>
  </NumberField>
</template>
