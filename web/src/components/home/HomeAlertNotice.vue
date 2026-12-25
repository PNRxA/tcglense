<script setup lang="ts">
import { computed } from 'vue'
import { BellRing, ChevronRight } from '@lucide/vue'
import { RouterLink } from 'vue-router'
import { useAlertsQuery } from '@/composables/useAlerts'
import { ALERT_FINISH_LABELS } from '@/lib/alertFinishes'
import type { AlertFinish } from '@/lib/api'

// The most recent price alert currently past its target, if there is one; nothing otherwise —
// including while the list loads, since most visits have no alert to show and a placeholder
// would come and go. Amounts are the alert's own USD figures, as the alerts page prints them.
const query = useAlertsQuery()
const triggered = computed(() =>
  (query.data.value?.data ?? [])
    .filter((alert) => alert.triggered && alert.is_active)
    .sort((a, b) => (b.last_triggered_at ?? '').localeCompare(a.last_triggered_at ?? '')),
)
const latest = computed(() => triggered.value[0])
const price = computed(() => latest.value?.target.current_price ?? latest.value?.last_price)
const finish = computed(() => {
  const slug = latest.value?.finish
  return !slug || slug === 'nonfoil'
    ? ''
    : ` ${(ALERT_FINISH_LABELS[slug as AlertFinish] ?? slug).toLowerCase()}`
})
</script>

<template>
  <RouterLink
    v-if="latest"
    to="/alerts"
    class="bg-warning/10 border-warning/40 hover:bg-warning/15 focus-visible:ring-ring/50 flex items-center gap-3 rounded-xl border p-4 transition-colors outline-none focus-visible:ring-3"
  >
    <BellRing class="text-warning size-5 shrink-0" aria-hidden="true" />
    <span class="min-w-0 flex-1">
      <span class="block text-sm font-semibold">
        {{ latest.target.name }}{{ finish
        }}{{ price ? ` is now $${price}` : ' reached its target' }}
      </span>
      <span class="text-muted-foreground block text-xs">
        Price alert triggered: at or {{ latest.direction }} ${{ latest.threshold }}
        <template v-if="triggered.length > 1"> · {{ triggered.length - 1 }} more</template>
      </span>
    </span>
    <ChevronRight class="text-muted-foreground size-4 shrink-0" aria-hidden="true" />
  </RouterLink>
  <p v-else-if="query.isError.value" class="text-muted-foreground text-sm">
    Couldn't check your price alerts.
    <button
      type="button"
      class="text-primary min-h-11 underline-offset-4 hover:underline md:min-h-0"
      @click="query.refetch()"
    >
      Try again
    </button>
  </p>
</template>
