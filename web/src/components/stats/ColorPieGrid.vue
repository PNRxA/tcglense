<script setup lang="ts">
import { computed } from 'vue'
import { RouterLink } from 'vue-router'
import type { AlmanacColorPie } from '@/lib/api'
import {
  COLOR_KEYS,
  colorBucket,
  formatCount,
  formatShare,
  pieCellLabel,
  pieMaxShare,
  pieRows,
  type PieReading,
} from '@/lib/almanac'
import { addTag } from '@/lib/searchBuilder'

// The colour pie as a heatmap: a row per function tag, a column per colour bucket, each cell
// the share for the chosen reading, its ink one sequential hue (the chart blue) scaled to the
// grid's strongest cell. The cell prints its percent, so no reading depends on the shade; its
// label carries the counts behind it. Each tag links to the card search for it (`otag:`).
const props = defineProps<{ game: string; pie: AlmanacColorPie; reading: PieReading }>()

const rows = computed(() => pieRows(props.pie, props.reading))
const maxShare = computed(() => pieMaxShare(rows.value))
const columns = COLOR_KEYS.map((key) => ({ key, ...colorBucket(key) }))

/** A cell's fill: the chart blue mixed into the surface, at most 70% so the text keeps its
 * contrast in both themes. */
function cellStyle(share: number | null) {
  if (share == null || !maxShare.value) return {}
  const strength = Math.round((share / maxShare.value) * 70)
  return { backgroundColor: `color-mix(in oklch, var(--chart-5) ${strength}%, transparent)` }
}

function searchFor(slug: string) {
  return { path: `/cards/${props.game}/cards`, query: { q: addTag('', 'oracle', slug) } }
}
</script>

<template>
  <div class="relative overflow-x-auto overscroll-x-contain rounded-md border">
    <table class="w-full min-w-[34rem] border-collapse text-sm tabular-nums">
      <thead>
        <tr class="bg-muted/60">
          <th scope="col" class="bg-muted sticky left-0 z-10 px-3 py-2 text-left font-medium">
            Function
          </th>
          <th
            v-for="col in columns"
            :key="col.key"
            scope="col"
            class="px-1 py-2 text-center font-medium"
            :title="col.label"
          >
            <span class="inline-flex items-center gap-1">
              <span
                class="size-2.5 rounded-full"
                :class="col.key === 'white' ? 'ring-muted-foreground/60 ring-1' : ''"
                :style="{ backgroundColor: col.color }"
                aria-hidden="true"
              />
              <span aria-hidden="true">{{ col.short }}</span>
              <span class="sr-only">{{ col.label }}</span>
            </span>
          </th>
        </tr>
      </thead>
      <tbody>
        <tr v-for="row in rows" :key="row.slug" class="border-t" :data-tag="row.slug">
          <th scope="row" class="bg-card sticky left-0 z-10 px-3 py-1.5 text-left font-normal">
            <RouterLink
              :to="searchFor(row.slug)"
              class="font-medium hover:underline"
              :title="row.description ?? undefined"
            >
              {{ row.label }}
            </RouterLink>
            <span class="text-muted-foreground block text-xs">
              {{ formatCount(row.cards) }} {{ row.cards === 1 ? 'card' : 'cards' }}
            </span>
          </th>
          <td
            v-for="cell in row.cells"
            :key="cell.key"
            class="hover:ring-ring/70 px-1 py-1.5 text-center text-xs hover:ring-2 hover:ring-inset"
            :class="cell.share == null || cell.count === 0 ? 'text-muted-foreground' : ''"
            :style="cellStyle(cell.share)"
            :title="pieCellLabel(row, cell, reading)"
            :aria-label="pieCellLabel(row, cell, reading)"
          >
            {{ cell.count === 0 && cell.share != null ? '·' : formatShare(cell.share) }}
          </td>
        </tr>
      </tbody>
      <tfoot v-if="reading === 'color'">
        <tr class="bg-muted/40 border-t">
          <th
            scope="row"
            class="bg-muted sticky left-0 z-10 px-3 py-1.5 text-left text-xs font-normal"
          >
            Non-land cards
          </th>
          <td
            v-for="col in columns"
            :key="col.key"
            class="text-muted-foreground px-1 py-1.5 text-center text-xs"
          >
            {{ formatCount(pie.totals[col.key]) }}
          </td>
        </tr>
      </tfoot>
    </table>
  </div>
</template>
