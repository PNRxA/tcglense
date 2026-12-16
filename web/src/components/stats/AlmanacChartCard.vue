<script setup lang="ts">
import { computed, ref } from 'vue'
import YearChart from '@/components/stats/YearChart.vue'
import { formatShare, type YearSeries } from '@/lib/almanac'

// One chart of the timeline as a section card: its title, a one-sentence takeaway, the chart,
// a legend (names carry identity — never the colour alone) and the same numbers as a table
// behind a disclosure, for anyone who can't or won't read the chart. With `toggleable`, each
// legend entry switches its series off (at least one stays on); a series keeps its colour
// whatever else is hidden, because the colour is the series' own, never its rank.
const props = withDefaults(
  defineProps<{
    title: string
    caption?: string | null
    span: readonly number[]
    series: readonly YearSeries[]
    kind: 'stack' | 'share' | 'line'
    format: (value: number) => string
    partialYear?: number | null
    toggleable?: boolean
    /** A short qualifier under the chart (e.g. how many creatures were averaged). */
    note?: string | null
    /** Draw the legend under the chart — off when the `controls` slot names the series. */
    legend?: boolean
  }>(),
  { caption: null, partialYear: null, toggleable: false, note: null, legend: true },
)

const hidden = ref<Set<string>>(new Set())
const shown = computed(() => props.series.filter((s) => !hidden.value.has(s.key)))

function toggle(key: string) {
  const next = new Set(hidden.value)
  if (next.has(key)) next.delete(key)
  else if (shown.value.length > 1) next.add(key)
  hidden.value = next
}

/** The table's rows: only the years with data (a gap year has nothing to tabulate). */
const tableRows = computed(() =>
  props.span
    .map((year, i) => {
      const values = props.series.map((s) => s.values[i] ?? null)
      const total = values.reduce<number>((n, v) => n + (v ?? 0), 0)
      return {
        year,
        cells: values.map((v) =>
          v == null
            ? '—'
            : props.kind === 'share'
              ? formatShare(total ? v / total : null)
              : props.format(v),
        ),
        hasData: values.some((v) => v != null),
      }
    })
    .filter((row) => row.hasData),
)
</script>

<template>
  <section class="bg-card min-w-0 rounded-xl border p-4 shadow-sm">
    <h2 class="text-base font-semibold">{{ title }}</h2>
    <p v-if="caption" class="text-muted-foreground mt-0.5 text-sm">{{ caption }}</p>
    <slot name="controls" />

    <YearChart
      class="mt-3"
      :span="span"
      :series="shown"
      :kind="kind"
      :format="format"
      :partial-year="partialYear"
      :label="caption ? `${title}. ${caption}` : title"
    />

    <div
      v-if="(legend && series.length > 1) || partialYear != null || note"
      class="text-muted-foreground mt-2 flex flex-wrap items-center gap-x-4 gap-y-1 text-xs"
    >
      <template v-if="legend && series.length > 1">
        <component
          :is="toggleable ? 'button' : 'span'"
          v-for="s in series"
          :key="s.key"
          :type="toggleable ? 'button' : undefined"
          :aria-pressed="toggleable ? !hidden.has(s.key) : undefined"
          class="flex items-center gap-1.5"
          :class="[
            toggleable ? 'hover:text-foreground rounded-sm' : '',
            hidden.has(s.key) ? 'line-through opacity-60' : '',
          ]"
          @click="toggleable && toggle(s.key)"
        >
          <span
            class="size-2.5 shrink-0"
            :class="[
              kind === 'line' ? 'rounded-full' : 'rounded-[2px]',
              s.outlined ? 'ring-muted-foreground/60 ring-1' : '',
            ]"
            :style="{ backgroundColor: s.color }"
            aria-hidden="true"
          />
          {{ s.label }}
        </component>
      </template>
      <span v-if="partialYear != null">* {{ partialYear }} so far</span>
      <span v-if="note">{{ note }}</span>
    </div>

    <details class="mt-3 text-sm">
      <summary class="text-muted-foreground hover:text-foreground w-fit cursor-pointer text-xs">
        Show as a table
      </summary>
      <div class="mt-2 max-h-80 overflow-auto rounded-md border">
        <table class="w-full text-xs tabular-nums">
          <thead class="bg-muted/60 sticky top-0">
            <tr>
              <th scope="col" class="px-2 py-1.5 text-left font-medium">Year</th>
              <th
                v-for="s in series"
                :key="s.key"
                scope="col"
                class="px-2 py-1.5 text-right font-medium whitespace-nowrap"
              >
                {{ s.label }}
              </th>
            </tr>
          </thead>
          <tbody>
            <tr v-for="row in tableRows" :key="row.year" class="border-t">
              <th scope="row" class="px-2 py-1 text-left font-normal">
                {{ row.year }}<span v-if="row.year === partialYear"> (so far)</span>
              </th>
              <td v-for="(cell, i) in row.cells" :key="i" class="px-2 py-1 text-right">
                {{ cell }}
              </td>
            </tr>
          </tbody>
        </table>
      </div>
    </details>
  </section>
</template>
