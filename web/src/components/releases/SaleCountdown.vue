<script setup lang="ts">
import { computed, watch } from 'vue'
import { Timer } from '@lucide/vue'
import type { SecretLairSale } from '@/lib/api'
import { useNow } from '@/composables/useNow'
import {
  SALE_SCHEDULE_NOTE,
  formatCountdown,
  formatSaleInstant,
  saleCountdown,
} from '@/lib/saleCountdown'

// One Secret Lair sale's usual schedule, live: what it covers ("Secret Lair sale · 3 drops"),
// when the pre-queue opens, when the sale starts (both in the viewer's own time zone), and a
// countdown to whichever comes next. The schedule is Wizards' convention, decided once by the
// API — this only renders it. Mounted only while the sale is still ahead (by `SaleGroup`), so
// the shared clock runs only while something counts down; once the start passes it tells the
// parent (`started`) and the group dissolves.
const props = defineProps<{ sale: SecretLairSale; dropCount: number }>()
const emit = defineEmits<{ started: [] }>()

const now = useNow()
const state = computed(() => saleCountdown(props.sale, now.value))
const heading = computed(
  () => `Secret Lair sale · ${props.dropCount} ${props.dropCount === 1 ? 'drop' : 'drops'}`,
)
const countdown = computed(() => (state.value ? formatCountdown(state.value.remainingMs) : ''))

watch(
  () => state.value?.phase ?? 'live',
  (phase) => {
    if (phase === 'live') emit('started')
  },
  { immediate: true },
)
</script>

<template>
  <div v-if="state && state.phase !== 'live'" class="px-2 pt-1 sm:px-1">
    <p class="text-info text-xs font-semibold tracking-wide uppercase">{{ heading }}</p>
    <p class="mt-1.5 flex flex-wrap items-center gap-x-2 gap-y-1 text-sm">
      <template v-if="state.phase === 'before-queue'">
        <span class="inline-flex items-center gap-2 whitespace-nowrap">
          <Timer class="text-muted-foreground size-4 shrink-0" />
          <span class="font-medium">Queue opens in</span>
          <span role="timer" class="text-info font-semibold tabular-nums">
            {{ countdown }}
          </span>
        </span>
      </template>
      <template v-else>
        <Timer class="text-muted-foreground size-4 shrink-0" />
        <span class="bg-success/15 text-success rounded-md px-1.5 py-0.5 text-xs font-medium">
          Queue open
        </span>
        <span class="whitespace-nowrap">
          <span class="font-medium">Sale starts in</span>
          <span role="timer" class="text-warning ml-1.5 font-semibold tabular-nums">
            {{ countdown }}
          </span>
        </span>
      </template>
    </p>
    <!-- Label beside value from `sm` up; stacked on a phone, so a time never wraps mid-way. -->
    <dl class="mt-2 grid gap-x-3 text-sm sm:grid-cols-[auto_1fr] sm:gap-y-0.5">
      <dt class="text-muted-foreground text-xs sm:text-sm">Queue opens</dt>
      <dd>
        <time :datetime="sale.queue_opens_at">{{ formatSaleInstant(state.queueOpensAt) }}</time>
      </dd>
      <dt class="text-muted-foreground mt-1.5 text-xs sm:mt-0 sm:text-sm">Sale starts</dt>
      <dd>
        <time :datetime="sale.starts_at">{{ formatSaleInstant(state.startsAt) }}</time>
      </dd>
    </dl>
    <p class="text-muted-foreground mt-2 text-xs">{{ SALE_SCHEDULE_NOTE }}</p>
  </div>
</template>
