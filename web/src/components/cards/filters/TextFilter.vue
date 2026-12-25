<script setup lang="ts">
import { useId } from 'vue'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'

// One labelled free-text filter.
defineProps<{ label: string; placeholder: string }>()
const model = defineModel<string>({ required: true })
const id = useId()
</script>

<template>
  <div class="space-y-2">
    <Label :for="id">{{ label }}</Label>
    <Input
      :id="id"
      v-model="model"
      type="text"
      class="h-8"
      :placeholder="placeholder"
      autocomplete="off"
    />
  </div>
</template>
