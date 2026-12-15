<script setup lang="ts">
import { computed } from 'vue'
import ReleaseEntry from '@/components/releases/ReleaseEntry.vue'
import SaleCountdown from '@/components/releases/SaleCountdown.vue'
import type { SecretLairSale } from '@/lib/api'
import type { CalendarEntry } from '@/lib/releases'

// The drops that share one still-ahead Secret Lair sale (a superdrop's sale day), framed together
// under one countdown instead of each row repeating it. The grouping is `monthItems`'; this is
// markup. When the countdown reports the start it bubbles `started` up, the view re-judges the
// month, and the group dissolves back into plain rows.
const props = defineProps<{
  game: string
  sale: SecretLairSale
  entries: CalendarEntry[]
  tenseAt?: number
}>()
const emit = defineEmits<{ started: [] }>()

const label = computed(
  () =>
    `Secret Lair sale, ${props.entries.length} ${props.entries.length === 1 ? 'drop' : 'drops'}`,
)
</script>

<template>
  <div
    role="group"
    :aria-label="label"
    class="border-info/30 bg-info/5 space-y-2 rounded-2xl border p-2 sm:space-y-3 sm:p-3"
  >
    <SaleCountdown :sale="sale" :drop-count="entries.length" @started="emit('started')" />
    <ReleaseEntry
      v-for="entry in entries"
      :key="entry.key"
      :game="game"
      :entry="entry"
      :tense-at="tenseAt"
    />
  </div>
</template>
