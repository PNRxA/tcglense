<script setup lang="ts">
import { computed } from 'vue'
import { ChevronLeft, ChevronRight } from '@lucide/vue'
import { Button } from '@/components/ui/button'
import BinderCoverPage from '@/components/binders/BinderCoverPage.vue'
import BinderSlotCell from '@/components/binders/BinderSlotCell.vue'
import { useBinderPages } from '@/composables/useBinderPages'
import { useCardNavList } from '@/composables/useCardNavList'
import type { BinderDetail, BinderReservedSlot, BinderSlot } from '@/lib/api'
import { normalizeBinderColor, shadeColor } from '@/lib/binderColor'
import { binderCardIds, usedPositions } from '@/lib/binderPages'
import type { SlotOwnership } from '@/lib/binderOwnership'
import type { SlotLanding } from '@/lib/binderArrange'

// The open binder: the current page — or, on a wide screen, the two-page spread — as
// rows × cols pockets, framed in the binder's own colour, with page turning under it (and on
// the arrow keys). Owner and public pages share it; `readonly` drops every control, and
// `owned` (a signed-in visitor on someone else's public binder) hands each pocket the
// visitor's own copies of its printing. Reserved pockets (gaps — an import's or reserved by
// hand; the owner's read only) count toward the pages like filled ones. A binder with a front
// cover opens on it — the cover alone (`BinderCoverPage`), before page 1, even on a wide
// screen; its pockets are pockets like any page's (filled, reserved or empty, same events).
// A card opened in the shared card modal from a pocket steps prev/next through the binder's
// cards in slot order — the cover first, then every page, not just the spread on show (the
// whole binder is already loaded). While something is being placed, `landing` says what each
// pocket offers (`BinderSlotCell`'s overlay); in rearrange mode (`selecting`) the page pockets
// toggle their selection and the cover's are locked — it isn't part of the page order, which a
// line under it says. In rearrange mode and while a rearranging landing spot is picked
// (`picking`) a page pocket's own controls are frozen, so nothing but a landing overlay (or the
// selection toggle) acts — no menu, add button or drag can drop a selection. While a landing
// spot is picked, `reach` (its furthest landing slot) keeps the pages up to it reachable. The
// pockets on show are exposed (`visiblePositions`) for "Select page".
const props = defineProps<{
  game: string
  binder: Pick<
    BinderDetail,
    'name' | 'rows' | 'cols' | 'cover_slots' | 'color' | 'slots' | 'reserved'
  >
  readonly?: boolean
  moving?: number | null
  /** The landing spot each pocket offers while something is being placed (none = not one). */
  landing?: (position: number) => SlotLanding | null
  busy?: boolean
  /** The viewer's ownership per slot position (`useBinderOwnership`); absent = no overlay. */
  owned?: ReadonlyMap<number, SlotOwnership>
  /** Rearrange mode: page pockets toggle their selection. */
  selecting?: boolean
  selected?: ReadonlySet<number>
  /** A landing spot is being picked: selection holds still (still shown) until it lands. */
  picking?: boolean
  /** The furthest page slot a landing spot being picked may take (none = the usual pages). */
  reach?: number | null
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
  shiftFrom: [position: number]
  insertPocket: [position: number]
  closeUp: [position: number]
  toggle: [position: number, range: boolean]
}>()

const bySlot = computed(() => {
  const map = new Map<number, BinderSlot>()
  for (const slot of props.binder.slots) map.set(slot.position, slot)
  return map
})
const reservedBySlot = computed(() => {
  const map = new Map<number, BinderReservedSlot>()
  for (const slot of props.binder.reserved) map.set(slot.position, slot)
  return map
})
useCardNavList(
  () => props.game,
  computed(() => binderCardIds(props.binder.slots)),
)
const pages = useBinderPages({
  rows: computed(() => props.binder.rows),
  cols: computed(() => props.binder.cols),
  coverSlots: computed(() => props.binder.cover_slots),
  positions: computed(() => usedPositions(props.binder)),
  reach: computed(() => props.reach ?? null),
})

// A page's width follows its column count (few columns would otherwise make huge cards), and
// the frame hugs the pages on show, so a narrow binder doesn't float in a sea of cover.
const PER_COLUMN_REM = 9.5
const pageMax = computed(() => `${props.binder.cols * PER_COLUMN_REM}rem`)
const frame = computed(() => {
  const color = normalizeBinderColor(props.binder.color)
  return {
    backgroundColor: color,
    borderColor: shadeColor(color, 0.3),
    maxWidth: `${pages.perView.value * props.binder.cols * PER_COLUMN_REM + 2}rem`,
  }
})
const gridStyle = computed(() => ({
  gridTemplateColumns: `repeat(${props.binder.cols}, minmax(0, 1fr))`,
}))

defineExpose({
  /** The page slots on show (none on the cover). */
  visiblePositions: computed(() => pages.visible.value.flatMap((leaf) => leaf.positions)),
})
</script>

<template>
  <div>
    <BinderCoverPage
      v-if="pages.onCover.value"
      :game="game"
      :binder="binder"
      :by-slot="bySlot"
      :reserved-by-slot="reservedBySlot"
      :readonly="readonly"
      :moving="moving"
      :landing="landing"
      :busy="busy"
      :owned="owned"
      :locked="selecting"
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
    <div
      v-else
      class="mx-auto flex w-full justify-center gap-1 rounded-xl border-4 p-1.5 shadow-card sm:p-2"
      :style="frame"
      data-testid="binder-spread"
    >
      <section
        v-for="(leaf, i) in pages.visible.value"
        :key="leaf.page"
        class="bg-card min-w-0 flex-1 rounded-lg p-2 sm:p-3"
        :class="pages.visible.value.length > 1 ? (i === 0 ? 'rounded-r-sm' : 'rounded-l-sm') : ''"
        :style="{ maxWidth: pageMax }"
        :aria-label="leaf.blank ? undefined : `Page ${leaf.page + 1}`"
      >
        <div v-if="!leaf.blank" class="grid gap-2 sm:gap-3" :style="gridStyle">
          <BinderSlotCell
            v-for="position in leaf.positions"
            :key="position"
            :game="game"
            :position="position"
            :pocket="bySlot.get(position)"
            :reserved="reservedBySlot.get(position)"
            :readonly="readonly"
            :moving="moving"
            :landing="landing?.(position) ?? null"
            :busy="busy"
            :owned="owned?.get(position)"
            :selectable="selecting && !picking"
            :frozen="selecting || picking"
            :selected="selected?.has(position)"
            @add="emit('add', $event)"
            @remove="emit('remove', $event)"
            @pick-up="emit('pickUp', $event)"
            @drag-start="emit('dragStart', $event)"
            @drag-end="emit('dragEnd')"
            @drop="emit('drop', $event)"
            @fill="emit('fill', $event)"
            @clear="emit('clear', $event)"
            @reserve="emit('reserve', $event)"
            @shift-from="emit('shiftFrom', $event)"
            @insert-pocket="emit('insertPocket', $event)"
            @close-up="emit('closeUp', $event)"
            @toggle="(p: number, range: boolean) => emit('toggle', p, range)"
          />
        </div>
        <p v-if="!leaf.blank" class="text-muted-foreground mt-2 text-center text-xs tabular-nums">
          {{ leaf.page + 1 }}
        </p>
      </section>
    </div>

    <p
      v-if="selecting && pages.onCover.value"
      class="text-muted-foreground mt-3 text-center text-sm"
    >
      The cover isn't part of the page order — turn to page 1 to select pockets.
    </p>

    <nav class="mt-4 flex items-center justify-center gap-3" aria-label="Binder pages">
      <Button
        variant="outline"
        size="sm"
        :disabled="!pages.canPrev.value"
        aria-label="Previous page"
        @click="pages.prev"
      >
        <ChevronLeft class="size-4" /> Prev
      </Button>
      <span
        class="text-muted-foreground min-w-32 text-center text-sm tabular-nums"
        aria-live="polite"
      >
        {{ pages.label.value }}
      </span>
      <Button
        variant="outline"
        size="sm"
        :disabled="!pages.canNext.value"
        aria-label="Next page"
        @click="pages.next"
      >
        Next <ChevronRight class="size-4" />
      </Button>
    </nav>
  </div>
</template>
