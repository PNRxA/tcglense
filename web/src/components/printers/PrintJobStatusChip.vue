<script setup lang="ts">
import { computed } from 'vue'
import { jobStatusChip } from '@/lib/printers'

const props = defineProps<{ status: string }>()
const chip = computed(() => jobStatusChip(props.status))
</script>

<template>
  <span
    class="inline-flex items-center rounded-md px-1.5 py-0.5 text-xs font-medium whitespace-nowrap"
    :class="chip.classes"
  >
    {{ chip.label }}
  </span>
</template>
