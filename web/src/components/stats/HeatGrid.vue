<script setup lang="ts">
import { computed } from 'vue'
import { RouterLink } from 'vue-router'
import { formatShare, type HeatCell, type HeatColumn, type HeatRow } from '@/lib/almanac'

// A share heatmap: a row per item (a function tag), a column per bucket (a colour, a rarity, a
// card type), each cell a 0–1 share. The ink is one sequential hue (the chart blue) mixed into
// the surface, scaled to the grid's strongest cell and capped at 70% so the text keeps its
// contrast in both themes; every cell prints its percent, so nothing depends on the shade, and
// its label carries the counts behind it. A share over nothing is "—"; a zero count is a dot.
// Equal bucket columns (a fixed layout) beside a fixed-width, sticky row heading; the table
// scrolls inside its own box on a phone.

const props = defineProps<{
  columns: readonly HeatColumn[]
  rows: readonly HeatRow[]
  /** The row-heading column's header. */
  heading: string
  /** An optional last row of plain text per column (e.g. each bucket's total). */
  footer?: { label: string; cells: readonly string[] } | null
}>()

// What the columns need before the grid scrolls: a one-letter header takes less than a word.
const minWidth = computed(
  () => `${10 + props.columns.reduce((sum, col) => sum + (col.short ? 3.5 : 5.5), 0)}rem`,
)

const maxShare = computed(() => {
  let max = 0
  for (const row of props.rows) for (const cell of row.cells) max = Math.max(max, cell.share ?? 0)
  return max
})

function cellStyle(share: number | null) {
  if (share == null || !maxShare.value) return {}
  const strength = Math.round((share / maxShare.value) * 70)
  return { backgroundColor: `color-mix(in oklch, var(--chart-5) ${strength}%, transparent)` }
}

function cellText(cell: HeatCell): string {
  if (cell.share == null) return '—'
  return cell.count === 0 ? '·' : formatShare(cell.share)
}
</script>

<template>
  <div class="relative overflow-x-auto overscroll-x-contain rounded-md border">
    <table class="w-full table-fixed border-collapse text-sm tabular-nums" :style="{ minWidth }">
      <thead>
        <tr class="bg-muted/60">
          <th
            scope="col"
            class="bg-muted sticky left-0 z-10 w-32 px-3 py-2 text-left font-medium sm:w-40"
          >
            {{ heading }}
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
                v-if="col.swatch"
                class="size-2.5 rounded-full"
                :class="col.outlined ? 'ring-muted-foreground/60 ring-1' : ''"
                :style="{ backgroundColor: col.swatch }"
                aria-hidden="true"
              />
              <template v-if="col.short">
                <span aria-hidden="true">{{ col.short }}</span>
                <span class="sr-only">{{ col.label }}</span>
              </template>
              <span v-else class="text-xs">{{ col.label }}</span>
            </span>
          </th>
        </tr>
      </thead>
      <tbody>
        <tr v-for="row in rows" :key="row.key" class="border-t" :data-row="row.key">
          <th scope="row" class="bg-card sticky left-0 z-10 px-3 py-1.5 text-left font-normal">
            <RouterLink
              v-if="row.to"
              :to="row.to"
              class="font-medium hover:underline"
              :title="row.title ?? undefined"
            >
              {{ row.label }}
            </RouterLink>
            <span v-else class="font-medium" :title="row.title ?? undefined">{{ row.label }}</span>
            <span v-if="row.sublabel" class="text-muted-foreground block text-xs">
              {{ row.sublabel }}
            </span>
          </th>
          <td
            v-for="cell in row.cells"
            :key="cell.key"
            class="hover:ring-ring/70 px-1 py-1.5 text-center text-xs hover:ring-2 hover:ring-inset"
            :class="cell.share == null || cell.count === 0 ? 'text-muted-foreground' : ''"
            :style="cellStyle(cell.share)"
            :title="cell.label"
            :aria-label="cell.label"
          >
            {{ cellText(cell) }}
          </td>
        </tr>
      </tbody>
      <tfoot v-if="footer">
        <tr class="bg-muted/40 border-t">
          <th
            scope="row"
            class="bg-muted sticky left-0 z-10 px-3 py-1.5 text-left text-xs font-normal"
          >
            {{ footer.label }}
          </th>
          <td
            v-for="(text, i) in footer.cells"
            :key="i"
            class="text-muted-foreground px-1 py-1.5 text-center text-xs"
          >
            {{ text }}
          </td>
        </tr>
      </tfoot>
    </table>
  </div>
</template>
