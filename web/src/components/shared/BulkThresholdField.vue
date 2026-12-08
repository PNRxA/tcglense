<script setup lang="ts">
import { computed } from 'vue'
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

// The one bulk-threshold control, bound straight to the per-device preference store: the
// settings page's "Bulk threshold (USD)" card and the collection landing's in-place cog
// popover both render it, so the step, bounds, USD formatting and accessible name live here
// once. Each committed change writes the store immediately (the collection value queries key
// on it and refetch). The field edits dollars; the store holds whole cents — the round trip
// goes through the bulk-threshold helpers so a cleared / sub-cent / out-of-range entry always
// resolves to a valid, clamped cents value.
const bulkThreshold = useBulkThresholdStore()

const thresholdDollars = computed({
  get: () => centsToDollars(bulkThreshold.cents),
  set: (dollars: number) => bulkThreshold.setCents(dollarsToCents(dollars)),
})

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
