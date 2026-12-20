<script setup lang="ts">
import { computed } from 'vue'
import { Globe, Library, Link2 } from '@lucide/vue'
import CardImage from '@/components/cards/CardImage.vue'
import { useCurrency } from '@/composables/useCurrency'
import type { BinderPreviewCard } from '@/lib/api'
import { binderCoverStyle } from '@/lib/binderColor'
import {
  coverColumns,
  coverPocketNumber,
  coverPositions,
  coverRows,
  isCoverPosition,
} from '@/lib/binderPages'

// A binder drawn as a binder: a cover in the owner's colour (data, so an inline style — the
// one exception to "colour is tokens", see lib/binderColor.ts) with a darker spine and its
// rings, the name in an ink derived from the cover so it reads on any colour, chips, and a
// window onto the first few cards — or, when the preview leads with the front cover's pockets
// (negative positions), the cover's own display window: every pocket in its `coverColumns`
// layout, each previewed card in its pocket and the empty ones drawn empty. Presentational
// only — `BinderTile` makes it a link.
const props = withDefaults(
  defineProps<{
    game: string
    name: string
    color: string
    linked: boolean
    isPublic: boolean
    cardCount: number
    valueUsd: string | null
    preview?: BinderPreviewCard[]
    /** Front-cover display pockets (0 = none). */
    coverSlots?: number
    /** The public (someone else's) reading: no collection wording, the game named instead. */
    readonly?: boolean
  }>(),
  { preview: () => [], coverSlots: 0, readonly: false },
)

const money = useCurrency()
const value = computed(() => money.formatUsd(props.valueUsd))
const style = computed(() => binderCoverStyle(props.color))

/** The cover's pockets, each with its previewed card, when the preview is the cover's. */
const coverWindow = computed(() => {
  const first = props.preview[0]
  if (!first || !isCoverPosition(first.position)) return null
  const slots = Math.max(
    props.coverSlots,
    ...props.preview.map((cell) => coverPocketNumber(cell.position)),
  )
  const byPosition = new Map(props.preview.map((cell) => [cell.position, cell]))
  return {
    pockets: coverPositions(slots).map((position) => ({
      position,
      cell: byPosition.get(position),
    })),
    columns: coverColumns(slots),
    rows: coverRows(slots),
  }
})
/** Each pocket as wide as the window allows on both axes (a container query), capped. */
const windowGrid = computed(() => {
  const w = coverWindow.value
  if (!w) return {}
  const gap = 0.25
  const byWidth = `(100cqw - ${0.5 + (w.columns - 1) * gap}rem) / ${w.columns}`
  const byHeight = `(100cqh - ${0.5 + (w.rows - 1) * gap}rem) / ${w.rows} * ${61 / 85}`
  return {
    gap: `${gap}rem`,
    gridTemplateColumns: `repeat(${w.columns}, min(5.5rem, calc(${byWidth}), calc(${byHeight})))`,
  }
})
/** The i-th of n fanned preview cards: overlapped, tilted out from the middle. */
function fanStyle(i: number, n: number): Record<string, string> {
  const mid = (n - 1) / 2
  const offset = i - mid
  return {
    marginLeft: i === 0 ? '0' : '-12%',
    transform: `rotate(${offset * 6}deg) translateY(${Math.abs(offset) * 6}%)`,
    zIndex: String(i),
  }
}
</script>

<template>
  <div
    class="shadow-card relative flex aspect-[4/5] overflow-hidden rounded-l-md rounded-r-xl"
    :style="style"
    data-testid="binder-cover"
  >
    <!-- Spine + rings. -->
    <div
      class="relative flex w-5 shrink-0 flex-col items-center justify-evenly py-6"
      style="background-color: var(--binder-spine)"
      aria-hidden="true"
    >
      <span
        v-for="ring in 3"
        :key="ring"
        class="size-2 rounded-full"
        style="background-color: color-mix(in srgb, currentColor 35%, transparent)"
      />
    </div>
    <!-- A faint inner edge so a near-white cover still has a visible boundary. -->
    <div
      class="pointer-events-none absolute inset-0 rounded-[inherit]"
      style="box-shadow: inset 0 0 0 1px color-mix(in srgb, currentColor 14%, transparent)"
      aria-hidden="true"
    />

    <div class="flex min-w-0 flex-1 flex-col gap-2 p-3 sm:p-4">
      <p
        class="line-clamp-2 shrink-0 text-sm leading-tight font-semibold break-words sm:text-base"
        :title="name"
      >
        {{ name }}
      </p>
      <div class="flex shrink-0 flex-wrap gap-1 text-[0.7rem] font-medium">
        <span
          v-if="readonly"
          class="rounded-full px-2 py-0.5 uppercase"
          style="background-color: color-mix(in srgb, currentColor 14%, transparent)"
          >{{ game }}</span
        >
        <span
          v-else
          class="inline-flex items-center gap-1 rounded-full px-2 py-0.5"
          style="background-color: color-mix(in srgb, currentColor 14%, transparent)"
        >
          <component :is="linked ? Link2 : Library" class="size-3" aria-hidden="true" />
          <template v-if="linked">
            <span class="sm:hidden">Linked</span
            ><span class="hidden sm:inline">Linked to collection</span>
          </template>
          <template v-else>Standalone</template>
        </span>
        <span
          v-if="isPublic && !readonly"
          class="inline-flex items-center gap-1 rounded-full px-2 py-0.5"
          style="background-color: color-mix(in srgb, currentColor 14%, transparent)"
        >
          <Globe class="size-3" aria-hidden="true" /> Public
        </span>
      </div>

      <!-- The front cover's display window: its pockets, filled or empty. -->
      <div
        v-if="coverWindow"
        class="flex min-h-0 flex-1 items-center justify-center"
        style="container-type: size"
        aria-hidden="true"
        data-testid="binder-cover-window"
      >
        <div
          class="grid rounded-md p-1"
          :style="windowGrid"
          style="background-color: color-mix(in srgb, currentColor 12%, transparent)"
        >
          <div
            v-for="pocket in coverWindow.pockets"
            :key="pocket.position"
            class="drop-shadow-sm"
            :data-cover-pocket="coverPocketNumber(pocket.position)"
          >
            <CardImage
              v-if="pocket.cell"
              :game="game"
              :id="pocket.cell.card.id"
              :name="pocket.cell.card.name"
              :has-image="pocket.cell.card.has_image"
              size="small"
            />
            <div
              v-else
              class="aspect-[61/85] rounded-[4.76%_/_3.42%] border border-dashed"
              style="border-color: color-mix(in srgb, currentColor 40%, transparent)"
            />
          </div>
        </div>
      </div>
      <!-- The first few cards, fanned like a peek inside; an empty binder says so. -->
      <div
        v-else
        class="mt-auto flex min-h-0 items-end justify-center overflow-hidden pt-2"
        aria-hidden="true"
      >
        <template v-if="preview.length">
          <div
            v-for="(cell, i) in preview.slice(0, 4)"
            :key="cell.position"
            class="w-[30%] shrink-0 drop-shadow-md"
            :style="fanStyle(i, Math.min(preview.length, 4))"
          >
            <CardImage
              :game="game"
              :id="cell.card.id"
              :name="cell.card.name"
              :has-image="cell.card.has_image"
              size="small"
            />
          </div>
        </template>
        <div
          v-else
          class="flex aspect-[61/85] w-[30%] items-center justify-center rounded-[4.76%_/_3.42%] border border-dashed text-center text-[0.65rem] opacity-80"
          style="border-color: color-mix(in srgb, currentColor 40%, transparent)"
        >
          Empty
        </div>
      </div>

      <p class="shrink-0 text-xs tabular-nums opacity-90 sm:text-sm">
        {{ cardCount.toLocaleString() }} card{{ cardCount === 1 ? '' : 's' }}
        <span v-if="value"> · {{ value }}</span>
      </p>
    </div>
  </div>
</template>
