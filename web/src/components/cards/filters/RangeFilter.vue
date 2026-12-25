<script setup lang="ts">
import { computed, useId } from 'vue'
import {
  NumberField,
  NumberFieldContent,
  NumberFieldDecrement,
  NumberFieldIncrement,
  NumberFieldInput,
} from '@/components/ui/number-field'

// One min–max pair. `noun` completes the inputs' accessible names ("Minimum mana value");
// `floor` is the lowest value either end takes (left out for power, which can be negative).
withDefaults(defineProps<{ label: string; noun: string; floor?: number; decimals?: number }>(), {
  floor: undefined,
  decimals: 0,
})
const range = defineModel<{ min: string; max: string }>({ required: true })

// The NumberField models a `number` (empty = undefined/NaN); the builder stores each
// bound as a string ('' = unset), so map between them at the boundary.
type NumberModel = number | undefined
const strToNum = (s: string): NumberModel => {
  if (s === '') return undefined
  const n = Number(s)
  return Number.isNaN(n) ? undefined : n
}
const numToStr = (n: NumberModel): string => (n == null || Number.isNaN(n) ? '' : String(n))

const min = computed({
  get: () => strToNum(range.value.min),
  set: (value: NumberModel) => (range.value = { ...range.value, min: numToStr(value) }),
})
const max = computed({
  get: () => strToNum(range.value.max),
  set: (value: NumberModel) => (range.value = { ...range.value, max: numToStr(value) }),
})
const labelId = useId()
</script>

<template>
  <div class="space-y-2">
    <span :id="labelId" class="block text-sm leading-none font-medium">{{ label }}</span>
    <div class="flex items-center gap-2" role="group" :aria-labelledby="labelId">
      <NumberField
        v-model="min"
        :min="floor"
        :step-snapping="false"
        :format-options="{ maximumFractionDigits: decimals }"
        class="min-w-0 flex-1"
      >
        <NumberFieldContent>
          <NumberFieldDecrement />
          <NumberFieldInput placeholder="Min" :aria-label="`Minimum ${noun}`" />
          <NumberFieldIncrement />
        </NumberFieldContent>
      </NumberField>
      <span class="text-muted-foreground text-sm">–</span>
      <NumberField
        v-model="max"
        :min="floor"
        :step-snapping="false"
        :format-options="{ maximumFractionDigits: decimals }"
        class="min-w-0 flex-1"
      >
        <NumberFieldContent>
          <NumberFieldDecrement />
          <NumberFieldInput placeholder="Max" :aria-label="`Maximum ${noun}`" />
          <NumberFieldIncrement />
        </NumberFieldContent>
      </NumberField>
    </div>
  </div>
</template>
