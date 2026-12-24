<script setup lang="ts">
import { computed, useId } from 'vue'
import { Label } from '@/components/ui/label'
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select'

// One labelled single-select filter ('' = no filter). The default slot sits beside the
// trigger (the rarity field's "& up").
defineProps<{
  label: string
  options: readonly { value: string; label: string }[]
}>()
const model = defineModel<string>({ required: true })

// The Select can't use '' as an item value (reka reserves it for "no selection"), so the
// "Any" option rides a sentinel that maps back to the builder's empty value.
const ANY = 'any'
const selected = computed({
  get: () => model.value || ANY,
  set: (value: string) => (model.value = value === ANY ? '' : value),
})
const id = useId()
</script>

<template>
  <div class="space-y-2">
    <Label :for="id">{{ label }}</Label>
    <div class="flex items-center gap-2">
      <Select v-model="selected">
        <SelectTrigger :id="id" size="sm" class="w-full min-w-0" :aria-label="label">
          <SelectValue />
        </SelectTrigger>
        <SelectContent>
          <SelectItem v-for="option in options" :key="option.value" :value="option.value || ANY">
            {{ option.label }}
          </SelectItem>
        </SelectContent>
      </Select>
      <slot />
    </div>
  </div>
</template>
