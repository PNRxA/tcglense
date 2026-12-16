<script setup lang="ts">
import { computed, ref } from 'vue'
import { useElementWidth } from '@/composables/useElementWidth'
import { formatShare, niceScale, yearTicks, type YearSeries } from '@/lib/almanac'

// One year-by-year chart of the catalog-statistics timeline, hand-drawn in SVG: `stack` (bars,
// the series stacked), `share` (the same, each year normalised to 100%) or `line` (a line per
// series). Hand-drawn rather than unovis because these are a few dozen fixed year buckets —
// stacked categories, gaps for missing years, a flagged partial year — which plain SVG states
// directly, with no chunk to lazy-load.
//
// Drawn in real pixels off the container's measured width, so text never scales with the
// chart; a span too long for the box (34 years on a phone) keeps a minimum band per year and
// scrolls sideways inside the chart, never the page. A year with no data keeps its slot and
// draws nothing (bars) or breaks the line (lines); a line point with no neighbour, or any
// point on a short span, gets a visible dot, so a single year still shows.
const props = withDefaults(
  defineProps<{
    span: readonly number[]
    series: readonly YearSeries[]
    kind: 'stack' | 'share' | 'line'
    /** The year still under way: its marks are drawn faded and dashed. */
    partialYear?: number | null
    /** A value as the axis and the tooltip print it. */
    format: (value: number) => string
    /** Names the chart for assistive tech (the data table beside it carries the numbers). */
    label: string
  }>(),
  { partialYear: null },
)

const box = ref<HTMLElement | null>(null)
const boxWidth = useElementWidth(box)

const HEIGHT = 220
const PAD = { top: 12, right: 12, bottom: 24, left: 44 }
const MIN_BAND = 16

const width = computed(() =>
  Math.max(boxWidth.value, props.span.length * MIN_BAND + PAD.left + PAD.right),
)
const plotWidth = computed(() => width.value - PAD.left - PAD.right)
const plotHeight = HEIGHT - PAD.top - PAD.bottom
const band = computed(() => plotWidth.value / Math.max(1, props.span.length))
const cx = (i: number) => PAD.left + band.value * i + band.value / 2

/** The stack's total (or the line chart's highest point) per year. */
const totals = computed(() =>
  props.span.map((_, i) =>
    props.kind === 'line'
      ? Math.max(0, ...props.series.map((s) => s.values[i] ?? 0))
      : props.series.reduce((n, s) => n + (s.values[i] ?? 0), 0),
  ),
)

const scale = computed(() =>
  props.kind === 'share'
    ? { max: 1, ticks: [0, 0.25, 0.5, 0.75, 1] }
    : niceScale(Math.max(0, ...totals.value)),
)
const y = (value: number) => PAD.top + plotHeight - (value / scale.value.max) * plotHeight
const tickText = (value: number) =>
  props.kind === 'share' ? formatShare(value) : props.format(value)

// About one label per 44px, so years never collide.
const xTicks = computed(() => {
  const labels = yearTicks(props.span, Math.max(2, Math.floor(plotWidth.value / 44)))
  return labels.map((year) => ({ year, x: cx(props.span.indexOf(year)) }))
})

const barWidth = computed(() => Math.max(3, Math.min(band.value * 0.72, 40)))

interface Segment {
  key: string
  x: number
  y: number
  height: number
  color: string
  outlined: boolean
  partial: boolean
}

/** Stacked bar segments, bottom-up in series order, each a 2px surface gap above the last. */
const segments = computed<Segment[]>(() => {
  if (props.kind === 'line') return []
  const out: Segment[] = []
  props.span.forEach((year, i) => {
    const total = totals.value[i] ?? 0
    if (!total) return
    let base = 0
    for (const s of props.series) {
      const raw = s.values[i] ?? 0
      if (raw <= 0) continue
      const value = props.kind === 'share' ? raw / total : raw
      const top = y(base + value)
      const bottom = y(base)
      out.push({
        key: `${s.key}-${year}`,
        x: cx(i) - barWidth.value / 2,
        y: top,
        // At least a 1px sliver for a real value; the gap only where there's room for it.
        height: Math.max(1, bottom - top - (bottom - top > 3 ? 2 : 0)),
        color: s.color,
        outlined: !!s.outlined,
        partial: year === props.partialYear,
      })
      base += value
    }
  })
  return out
})

interface LinePath {
  key: string
  color: string
  solid: string
  dashed: string
  dots: { x: number; y: number; partial: boolean }[]
}

/** Each line as its solid runs, a dashed run into the partial year, and its dots. */
const lines = computed<LinePath[]>(() => {
  if (props.kind !== 'line') return []
  const dense = props.span.length > 12
  return props.series.map((s) => {
    let solid = ''
    let dashed = ''
    const dots: LinePath['dots'] = []
    s.values.forEach((value, i) => {
      if (value == null) return
      const prev = i > 0 ? s.values[i - 1] : null
      const next = i < s.values.length - 1 ? s.values[i + 1] : null
      const px = cx(i)
      const py = y(value)
      const partial = props.span[i] === props.partialYear
      if (prev != null) {
        const segment = `M${cx(i - 1)},${y(prev)}L${px},${py}`
        if (partial) dashed += segment
        else solid += segment
      }
      if (!dense || partial || (prev == null && next == null)) dots.push({ x: px, y: py, partial })
    })
    return { key: s.key, color: s.color, solid, dashed, dots }
  })
})

// --- Hover: one year at a time, a highlight band and a tooltip naming every series there. ---
const hovered = ref<number | null>(null)

function onPointer(event: PointerEvent) {
  const svg = event.currentTarget as SVGElement
  const x = event.clientX - svg.getBoundingClientRect().left
  const i = Math.floor((x - PAD.left) / band.value)
  hovered.value = i >= 0 && i < props.span.length ? i : null
}

const tooltip = computed(() => {
  const i = hovered.value
  if (i == null) return null
  const year = props.span[i]!
  const total = totals.value[i] ?? 0
  const rows = props.series
    .map((s) => ({ key: s.key, label: s.label, color: s.color, value: s.values[i] }))
    .filter((row) => row.value != null)
    .map((row) => ({
      ...row,
      text:
        props.kind === 'share'
          ? `${formatShare(total ? row.value! / total : null)} (${props.format(row.value!)})`
          : props.format(row.value!),
    }))
  // A tooltip box is ~180px wide: keep it inside the chart at either edge.
  const left = Math.min(Math.max(cx(i) - 90, 0), width.value - 180)
  return {
    year,
    partial: year === props.partialYear,
    rows,
    total: props.kind === 'stack' && props.series.length > 1 ? props.format(total) : null,
    left,
  }
})
</script>

<template>
  <div ref="box" class="relative overflow-x-auto overscroll-x-contain">
    <div class="relative" :style="{ width: `${width}px` }">
      <svg
        :width="width"
        :height="HEIGHT"
        :viewBox="`0 0 ${width} ${HEIGHT}`"
        role="img"
        :aria-label="label"
        class="block touch-pan-x"
        @pointermove="onPointer"
        @pointerdown="onPointer"
        @pointerleave="hovered = null"
      >
        <!-- Recessive grid and y labels. -->
        <g class="text-muted-foreground" font-size="11">
          <template v-for="tick in scale.ticks" :key="tick">
            <line
              :x1="PAD.left"
              :x2="width - PAD.right"
              :y1="y(tick)"
              :y2="y(tick)"
              stroke="var(--border)"
              stroke-width="1"
            />
            <text
              :x="PAD.left - 6"
              :y="y(tick)"
              text-anchor="end"
              dominant-baseline="middle"
              fill="currentColor"
            >
              {{ tickText(tick) }}
            </text>
          </template>
          <text
            v-for="tick in xTicks"
            :key="tick.year"
            :x="tick.x"
            :y="HEIGHT - 6"
            text-anchor="middle"
            fill="currentColor"
          >
            {{ tick.year }}{{ tick.year === partialYear ? '*' : '' }}
          </text>
        </g>

        <rect
          v-if="hovered != null"
          :x="PAD.left + band * hovered"
          :y="PAD.top"
          :width="band"
          :height="plotHeight"
          fill="var(--muted)"
          opacity="0.6"
        />

        <rect
          v-for="seg in segments"
          :key="seg.key"
          :x="seg.x"
          :y="seg.y"
          :width="barWidth"
          :height="seg.height"
          :rx="Math.min(2, barWidth / 4)"
          :fill="seg.color"
          :fill-opacity="seg.partial ? 0.45 : 1"
          :stroke="seg.partial ? seg.color : seg.outlined ? 'var(--muted-foreground)' : 'none'"
          :stroke-width="seg.partial || seg.outlined ? 1 : 0"
          :stroke-dasharray="seg.partial ? '3 2' : undefined"
          :stroke-opacity="seg.outlined && !seg.partial ? 0.6 : 1"
        />

        <g v-for="line in lines" :key="line.key">
          <path
            :d="line.solid"
            fill="none"
            :stroke="line.color"
            stroke-width="2"
            stroke-linejoin="round"
            stroke-linecap="round"
          />
          <path
            :d="line.dashed"
            fill="none"
            :stroke="line.color"
            stroke-width="2"
            stroke-dasharray="4 3"
          />
          <circle
            v-for="dot in line.dots"
            :key="`${dot.x}`"
            :cx="dot.x"
            :cy="dot.y"
            r="4"
            :fill="dot.partial ? 'var(--card)' : line.color"
            :stroke="dot.partial ? line.color : 'var(--card)'"
            stroke-width="2"
          />
        </g>
      </svg>

      <div
        v-if="tooltip"
        class="bg-popover text-popover-foreground pointer-events-none absolute top-1 z-10 w-[180px] rounded-md border px-2.5 py-1.5 text-xs shadow-md"
        :style="{ left: `${tooltip.left}px` }"
        aria-hidden="true"
      >
        <p class="font-medium">
          {{ tooltip.year
          }}<span v-if="tooltip.partial" class="text-muted-foreground"> so far</span>
        </p>
        <p v-if="!tooltip.rows.length" class="text-muted-foreground">No data</p>
        <p v-for="row in tooltip.rows" :key="row.key" class="flex items-center gap-1.5">
          <span class="size-2 shrink-0 rounded-full" :style="{ backgroundColor: row.color }" />
          <span class="min-w-0 flex-1 truncate">{{ row.label }}</span>
          <span class="tabular-nums">{{ row.text }}</span>
        </p>
        <p v-if="tooltip.total" class="text-muted-foreground mt-0.5 border-t pt-0.5 tabular-nums">
          Total {{ tooltip.total }}
        </p>
      </div>
    </div>
  </div>
</template>
