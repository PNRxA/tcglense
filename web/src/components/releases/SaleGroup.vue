<script setup lang="ts">
import { computed } from 'vue'
import ReleaseEntry from '@/components/releases/ReleaseEntry.vue'
import SaleCountdown from '@/components/releases/SaleCountdown.vue'
import type { SecretLairSale } from '@/lib/api'
import type { CalendarEntry } from '@/lib/releases'

// The drops that share one still-ahead Secret Lair sale (a superdrop's sale day), framed together
// under one countdown instead of each row repeating it. The grouping is `monthItems`'; this is
// markup. When the countdown reports the start it bubbles `started` up, the view re-judges the
// month, and the group dissolves back into plain rows. Which rows are expanded is not held
// here (this block unmounts at the start): `ReleaseGroupItems` owns it, passed in as
// `openKeys` and changed through `setOpen`, so an open row stays open as a plain row.
const props = defineProps<{
  game: string
  sale: SecretLairSale
  entries: CalendarEntry[]
  tenseAt?: number
  /** Entry keys of the rows the reader has expanded (owned by `ReleaseGroupItems`). */
  openKeys: ReadonlySet<string>
}>()
const emit = defineEmits<{ started: []; setOpen: [key: string, open: boolean] }>()

const label = computed(
  () =>
    `Secret Lair sale, ${props.entries.length} ${props.entries.length === 1 ? 'drop' : 'drops'}`,
)
</script>

<template>
  <div
    role="group"
    :aria-label="label"
    class="border-info/30 bg-info/5 grid grid-cols-1 items-start gap-2 rounded-2xl border p-2 sm:gap-3 sm:p-3 2xl:col-span-2 2xl:grid-cols-2"
  >
    <SaleCountdown
      class="2xl:col-span-2"
      :sale="sale"
      :drop-count="entries.length"
      @started="emit('started')"
    />
    <ReleaseEntry
      v-for="entry in entries"
      :key="entry.key"
      :game="game"
      :entry="entry"
      :tense-at="tenseAt"
      :expanded="openKeys.has(entry.key)"
      @update:expanded="emit('setOpen', entry.key, $event)"
    />
  </div>
</template>
