<script setup lang="ts">
import { computed } from 'vue'
import { matchStateChip, toneClasses } from '@/lib/leagues'

// A match's derived state as a chip — the design system's chip idiom over the status tokens
// (`lib/leagues.ts` decides the label and tone), never a palette literal.
const props = defineProps<{ state: string }>()

const chip = computed(() => matchStateChip(props.state))
</script>

<template>
  <span
    class="inline-flex shrink-0 items-center rounded-full border px-2 py-0.5 text-xs font-medium"
    :class="toneClasses(chip.tone)"
  >
    {{ chip.label }}
  </span>
</template>
