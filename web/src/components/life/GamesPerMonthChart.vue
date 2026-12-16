<script setup lang="ts">
import type { MonthBar } from '@/lib/lifePlayStats'
import { monthLabel } from '@/lib/lifePlayStats'

// Games started per UTC month as plain CSS columns — one series, so one colour (the first chart
// token, validated against the card surface in both themes) and no chart library on this route.
// A month with no games is a visible gap at zero height, not a missing column. The values are
// repeated in a visually-hidden table so the chart is never the only way to read them.
defineProps<{ bars: MonthBar[] }>()
</script>

<template>
  <div>
    <div class="flex h-32 items-end gap-1" aria-hidden="true">
      <div
        v-for="bar in bars"
        :key="bar.month"
        class="flex h-full min-w-0 flex-1 flex-col justify-end"
        :title="`${bar.label}: ${bar.games}`"
      >
        <div
          class="bg-chart-1 rounded-t-sm"
          :class="bar.games > 0 ? 'min-h-1' : ''"
          :style="{ height: `${bar.height * 100}%` }"
        />
      </div>
    </div>
    <div
      class="text-muted-foreground mt-1 flex justify-between text-xs tabular-nums"
      aria-hidden="true"
    >
      <span>{{ bars.length ? monthLabel(bars[0]!.month) : '' }}</span>
      <span v-if="bars.length > 1">{{ monthLabel(bars[bars.length - 1]!.month) }}</span>
    </div>
    <table class="sr-only">
      <caption>
        Games per month
      </caption>
      <thead>
        <tr>
          <th scope="col">Month</th>
          <th scope="col">Games</th>
        </tr>
      </thead>
      <tbody>
        <tr v-for="bar in bars" :key="bar.month">
          <td>{{ bar.label }}</td>
          <td>{{ bar.games }}</td>
        </tr>
      </tbody>
    </table>
  </div>
</template>
