<script setup lang="ts">
import { computed } from 'vue'
import BinderSlotCell from '@/components/binders/BinderSlotCell.vue'
import type { BinderDetail, BinderReservedSlot, BinderSlot } from '@/lib/api'
import { binderCoverStyle } from '@/lib/binderColor'
import {
  CARD_ASPECT,
  COVER_MAX_POCKET_REM,
  COVER_POCKET_CAPTION_REM,
  COVER_WINDOW_GAP_REM,
  COVER_WINDOW_PAD_REM,
  coverColumns,
  coverFootprint,
  coverPositions,
  coverRows,
} from '@/lib/binderPages'
import type { SlotOwnership } from '@/lib/binderOwnership'
import type { SlotLanding } from '@/lib/binderArrange'

// The binder's front cover, shown alone before page 1 (a closed binder): the owner's colour
// (data — the one inline-style colour, lib/binderColor.ts) with the spine and rings of the
// shelf's `BinderCover`, the name in the derived ink, and a display window of `cover_slots`
// pockets laid out by `coverColumns`. The pockets are the pages' own `BinderSlotCell`, so add,
// remove, pick up, drag, drop, a reserved gap (fill / reserve for another / clear — a cover
// pocket is reserved only by its explicit position), the "you own" chip and the
// not-in-collection badge work here unchanged. Sized near one page of the binder so turning to
// page 1 doesn't jump, but grown when a small page would leave its pockets unreadable
// (`coverFootprint`).
const props = defineProps<{
  game: string
  binder: Pick<BinderDetail, 'name' | 'color' | 'rows' | 'cols' | 'cover_slots'>
  bySlot: ReadonlyMap<number, BinderSlot>
  /** The owner's reserved pockets by position (a public read carries none). */
  reservedBySlot?: ReadonlyMap<number, BinderReservedSlot>
  readonly?: boolean
  moving?: number | null
  /** The landing spot each pocket offers while a card is being moved (none = not one). */
  landing?: (position: number) => SlotLanding | null
  busy?: boolean
  owned?: ReadonlyMap<number, SlotOwnership>
  /** Rearrange mode is on: the cover's pockets aren't selectable, so they're locked. */
  locked?: boolean
}>()
const emit = defineEmits<{
  add: [position: number]
  remove: [position: number]
  pickUp: [position: number]
  dragStart: [position: number]
  dragEnd: []
  drop: [position: number]
  fill: [position: number]
  clear: [position: number]
  reserve: [position: number]
}>()

const positions = computed(() => coverPositions(props.binder.cover_slots))
const columns = computed(() => coverColumns(positions.value.length))
const rows = computed(() => coverRows(positions.value.length))

// Near one page's footprint, grown for its own display window (`coverFootprint`).
const coverStyle = computed(() => {
  const { width, aspect } = coverFootprint(
    props.binder.rows,
    props.binder.cols,
    props.binder.cover_slots,
  )
  return {
    ...binderCoverStyle(props.binder.color),
    maxWidth: `${width}rem`,
    aspectRatio: String(aspect),
  }
})

// Each pocket is as wide as the window's container allows on both axes — card height plus
// the caption row per row, the window's padding and gaps out — capped so a lone pocket is a
// large card, not a poster (`coverPocketWidth` is the same arithmetic, in numbers).
const gridStyle = computed(() => {
  const c = columns.value
  const r = rows.value
  const gap = COVER_WINDOW_GAP_REM
  const pad = COVER_WINDOW_PAD_REM
  const byWidth = `(100cqw - ${pad + (c - 1) * gap}rem) / ${c}`
  const byHeight =
    `((100cqh - ${pad + (r - 1) * gap}rem) / ${r} - ${COVER_POCKET_CAPTION_REM}rem)` +
    ` * ${CARD_ASPECT}`
  return {
    gap: `${gap}rem`,
    gridTemplateColumns: `repeat(${c}, min(${COVER_MAX_POCKET_REM}rem, calc(${byWidth}), calc(${byHeight})))`,
  }
})
</script>

<template>
  <section
    class="shadow-card relative mx-auto flex w-full overflow-hidden rounded-l-lg rounded-r-2xl"
    :style="coverStyle"
    aria-label="Front cover"
    data-testid="binder-cover-page"
  >
    <!-- Spine + rings. -->
    <div
      class="flex w-6 shrink-0 flex-col items-center justify-evenly py-10 sm:w-8"
      style="background-color: var(--binder-spine)"
      aria-hidden="true"
    >
      <span
        v-for="ring in 3"
        :key="ring"
        class="size-2.5 rounded-full sm:size-3"
        style="background-color: color-mix(in srgb, currentColor 35%, transparent)"
      />
    </div>
    <!-- A faint inner edge so a near-white cover still has a visible boundary. -->
    <div
      class="pointer-events-none absolute inset-0 rounded-[inherit]"
      style="box-shadow: inset 0 0 0 1px color-mix(in srgb, currentColor 14%, transparent)"
      aria-hidden="true"
    />

    <div class="flex min-w-0 flex-1 flex-col gap-3 p-4 sm:gap-4 sm:p-6">
      <h2
        class="line-clamp-2 shrink-0 text-lg leading-tight font-semibold break-words sm:text-2xl"
        :title="binder.name"
      >
        {{ binder.name }}
      </h2>
      <!-- The display window, centred in what the title leaves; its size is the container's. -->
      <div class="flex min-h-0 flex-1 items-center justify-center" style="container-type: size">
        <div
          class="bg-card text-foreground rounded-lg p-2"
          style="box-shadow: 0 0 0 3px color-mix(in srgb, currentColor 18%, transparent)"
          data-testid="binder-cover-window"
        >
          <div class="grid" :style="gridStyle">
            <BinderSlotCell
              v-for="position in positions"
              :key="position"
              :game="game"
              :position="position"
              :pocket="bySlot.get(position)"
              :reserved="reservedBySlot?.get(position)"
              :readonly="readonly"
              :moving="moving"
              :landing="landing?.(position) ?? null"
              :busy="busy"
              :owned="owned?.get(position)"
              :locked="locked"
              @add="emit('add', $event)"
              @remove="emit('remove', $event)"
              @pick-up="emit('pickUp', $event)"
              @drag-start="emit('dragStart', $event)"
              @drag-end="emit('dragEnd')"
              @drop="emit('drop', $event)"
              @fill="emit('fill', $event)"
              @clear="emit('clear', $event)"
              @reserve="emit('reserve', $event)"
            />
          </div>
        </div>
      </div>
    </div>
  </section>
</template>
