<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from 'vue'
import PlayCard from '@/components/play/table/PlayCard.vue'
import PlayCardMenu from '@/components/play/table/PlayCardMenu.vue'
import PlayZoneVerbs from '@/components/play/table/PlayZoneVerbs.vue'
import { usePlayTableContext } from '@/composables/usePlayTable'
import { battlefieldLayout, cardPlacement, drawnCardBox } from '@/lib/playTable'
import type { PlayCardView } from '@/lib/api/play'

// One seat's board.
//
// Cards are placed by the `x`/`y` **fractions** the wire carries, never by pixels: the same
// board is drawn full-size in front of its owner and thumbnail-size in everyone else's strip,
// and a fraction is the only placement that survives both. A card's fraction is its *centre*
// (hence the `-50%` translate), which is also what `pointToFraction` returns for a pointer —
// so a card lands exactly under the finger that dropped it.
//
// `data-play-drop` is the whole drop-target protocol: the drag machine asks the document what
// is under the pointer and reads this attribute off it. Adding a new drop target anywhere on
// the table is one attribute, not a registration.
const props = withDefaults(
  defineProps<{
    seatId: number
    /** False for an opponent's board: it is watched, not operated. */
    interactive?: boolean
    /** A card's width as a percentage of the board, so boards scale as one piece. */
    cardWidth?: string
    /**
     * Whether cards carry their context menu. Defaults to {@link interactive} — but an
     * opponent's board sets it on regardless, because "take control of that" is reached from
     * the card it is about, and that card is on their side of the table.
     */
    menu?: boolean
  }>(),
  { interactive: true, cardWidth: '9.5%', menu: undefined },
)

const table = usePlayTableContext()
const el = ref<HTMLElement | null>(null)

// Only my own board defines the coordinate space drops resolve against. An opponent's
// thumbnail board never registers *and never clears* — a seat joining mid-game remounts those
// boards, and a naive `setBattlefield(null)` there would quietly unregister mine.
watch(
  () => [el.value, props.interactive] as const,
  ([node, interactive]) => {
    if (interactive) table.setBattlefield(node)
  },
  { immediate: true },
)
onBeforeUnmount(() => {
  if (props.interactive) table.setBattlefield(null)
})

const showMenu = computed(() => props.menu ?? props.interactive)

const items = computed(() =>
  battlefieldLayout(table.store.cardsIn(props.seatId, 'battlefield') as PlayCardView[]),
)

/**
 * A press on empty board starts a marquee (mouse only; `usePlaySelection` owns the gesture).
 * Presses on a card or a button bubble up here too, and are theirs, not the board's.
 */
function onBoardPointerDown(event: PointerEvent) {
  const node = el.value
  if (!props.interactive || !node) return
  const target = event.target
  if (target instanceof Element && target.closest('[data-play-card],button')) return
  table.selection.startMarquee(event, node, () => {
    const rect = node.getBoundingClientRect()
    // The box as drawn (edge-inset by `cardPlacement`), not the wire's raw centre.
    return items.value.map((item) => ({
      id: item.card.id,
      ...drawnCardBox(item.x, item.y, item.card.tapped, props.cardWidth, rect),
    }))
  })
}

const marqueeStyle = computed(() => {
  const rect = table.selection.marquee.value
  if (!rect || !props.interactive) return null
  return {
    left: `${rect.left * 100}%`,
    top: `${rect.top * 100}%`,
    width: `${(rect.right - rect.left) * 100}%`,
    height: `${(rect.bottom - rect.top) * 100}%`,
  }
})

function onPointerDown(event: PointerEvent, card: PlayCardView) {
  if (!props.interactive) return
  table.startCardDrag(event, card, 'battlefield')
}

function onEnter(event: PointerEvent, card: PlayCardView) {
  const target = event.currentTarget
  table.hoverCard(card, target instanceof HTMLElement ? target : null, event.pointerType)
}

function onLeave(event: PointerEvent) {
  table.hoverCard(null, null, event.pointerType)
}

function onFocus(event: FocusEvent, card: PlayCardView) {
  const target = event.currentTarget
  table.hoverCard(card, target instanceof HTMLElement ? target : null)
}
</script>

<template>
  <div
    ref="el"
    :data-play-drop="interactive ? 'battlefield' : undefined"
    :data-play-seat="seatId"
    class="border-border/60 relative h-full w-full touch-none overflow-hidden rounded-lg border [container-type:size]"
    :class="
      interactive
        ? 'bg-card [background-image:linear-gradient(to_right,var(--color-border)_1px,transparent_1px),linear-gradient(to_bottom,var(--color-border)_1px,transparent_1px)] [background-size:6.25%_12.5%] [background-blend-mode:soft-light]'
        : 'bg-muted/40'
    "
    role="group"
    aria-label="Battlefield"
    @pointerdown="onBoardPointerDown"
  >
    <p
      v-if="items.length === 0"
      class="text-muted-foreground pointer-events-none absolute inset-0 grid place-items-center text-xs"
    >
      {{ interactive ? 'Drag a card here to play it' : 'Nothing on the battlefield' }}
    </p>
    <div
      v-for="item in items"
      :key="item.card.id"
      class="absolute"
      :style="{
        ...cardPlacement(item.x, item.y, item.card.tapped, cardWidth),
        width: cardWidth,
        zIndex: item.zIndex,
        transform: 'translate(-50%, -50%)',
      }"
    >
      <PlayCardMenu v-if="showMenu" :card="item.card" zone="battlefield">
        <PlayCard
          :card="item.card"
          :game="table.store.game"
          size="small"
          :selected="table.selectedId.value === item.card.id"
          :picked="table.selection.has(item.card.id)"
          :dragging="table.drag.value?.cardId === item.card.id && table.drag.value.moved"
          @pointerdown="(event: PointerEvent) => onPointerDown(event, item.card)"
          @pointerenter="(event: PointerEvent) => onEnter(event, item.card)"
          @pointerleave="(event: PointerEvent) => onLeave(event)"
          @focus="(event: FocusEvent) => onFocus(event, item.card)"
          @blur="table.hoverCard(null, null)"
        />
      </PlayCardMenu>
      <PlayCard
        v-else
        :card="item.card"
        :game="table.store.game"
        size="small"
        :interactive="false"
        @pointerenter="(event: PointerEvent) => onEnter(event, item.card)"
        @pointerleave="(event: PointerEvent) => onLeave(event)"
      />
    </div>
    <div
      v-if="marqueeStyle"
      class="border-primary bg-primary/10 pointer-events-none absolute z-[9000] rounded-sm border"
      :style="marqueeStyle"
      aria-hidden="true"
    />
    <div v-if="interactive" class="absolute top-1 right-1 z-[9001]">
      <PlayZoneVerbs source="battlefield" />
    </div>
  </div>
</template>
