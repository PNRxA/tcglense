<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from 'vue'
import PlayCard from '@/components/play/table/PlayCard.vue'
import PlayCardMenu from '@/components/play/table/PlayCardMenu.vue'
import { usePlayTableContext } from '@/composables/usePlayTable'
import { battlefieldLayout } from '@/lib/playTable'
import type { PlayCardView } from '@/lib/api/play'

/** A card's height over its width (`PlayCard`'s `aspect-[61/85]`). */
const PLAY_CARD_ASPECT = 85 / 61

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

/** A card's width as a fraction of the board's width (the `cardWidth` prop, `9.5%` → 0.095). */
const widthShare = computed(() => {
  const share = Number.parseFloat(props.cardWidth) / 100
  return Number.isFinite(share) && share > 0 ? share : 0.095
})

/**
 * Where a card is drawn: its centre, held far enough in that the card's box — rotated, when
 * tapped — never pokes out of the board's `overflow-hidden` edge. Render-only: the wire's
 * `x`/`y` (and every drop) are untouched; a narrow or short board just draws an edge card
 * flush with the edge instead of cut off. The box is measured in container-query units of
 * the board (`cqw`), since a card's width is a share of the board's width and its height
 * follows from the 61:85 aspect.
 */
function placement(x: number, y: number, tapped: boolean) {
  const halfW = (widthShare.value / 2) * 100
  const halfH = halfW * PLAY_CARD_ASPECT
  const [alongX, alongY] = tapped ? [halfH, halfW] : [halfW, halfH]
  return {
    left: `clamp(${alongX}cqw, ${x * 100}%, calc(100% - ${alongX}cqw))`,
    top: `clamp(${alongY}cqw, ${y * 100}%, calc(100% - ${alongY}cqw))`,
  }
}

const items = computed(() =>
  battlefieldLayout(table.store.cardsIn(props.seatId, 'battlefield') as PlayCardView[]),
)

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
        ...placement(item.x, item.y, item.card.tapped),
        width: cardWidth,
        zIndex: item.z,
        transform: 'translate(-50%, -50%)',
      }"
    >
      <PlayCardMenu v-if="showMenu" :card="item.card" zone="battlefield">
        <PlayCard
          :card="item.card"
          :game="table.store.game"
          size="small"
          :selected="table.selectedId.value === item.card.id"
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
  </div>
</template>
