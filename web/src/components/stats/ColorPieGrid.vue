<script setup lang="ts">
import { computed } from 'vue'
import HeatGrid from '@/components/stats/HeatGrid.vue'
import type { AlmanacColorPie } from '@/lib/api'
import { COLOR_KEYS, colorBucket, formatCount, type HeatColumn, type HeatRow } from '@/lib/almanac'
import { pieCellLabel, type PieReading, pieRows } from '@/lib/almanacColorPie'
import { tagSearchLocation } from '@/lib/universalSearch'

// The colour pie as a heatmap (`HeatGrid`): a row per curated function tag, a column per
// colour bucket, each cell the share for the chosen reading. Each tag links to the card search
// for it (`otag:`); the "how much of each colour" reading adds each colour's card total.
const props = defineProps<{ game: string; pie: AlmanacColorPie; reading: PieReading }>()

const columns: HeatColumn[] = COLOR_KEYS.map((key) => {
  const bucket = colorBucket(key)
  return {
    key,
    label: bucket.label,
    short: bucket.short,
    swatch: bucket.color,
    outlined: key === 'white' || key === 'black',
  }
})

const rows = computed<HeatRow[]>(() =>
  pieRows(props.pie, props.reading).map((row) => ({
    key: row.slug,
    label: row.label,
    sublabel: `${formatCount(row.cards)} ${row.cards === 1 ? 'card' : 'cards'}`,
    title: row.description,
    to: tagSearchLocation(props.game, 'oracle', row.slug),
    cells: row.cells.map((cell) => ({
      key: cell.key,
      count: cell.count,
      share: cell.share,
      label: pieCellLabel(row, cell, props.reading),
    })),
  })),
)

const footer = computed(() =>
  props.reading === 'color'
    ? {
        label: 'Non-land cards',
        cells: COLOR_KEYS.map((key) => formatCount(props.pie.totals[key])),
      }
    : null,
)
</script>

<template>
  <HeatGrid heading="Function" :columns="columns" :rows="rows" :footer="footer" />
</template>
