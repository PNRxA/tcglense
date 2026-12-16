<script setup lang="ts">
import { computed } from 'vue'
import { Check } from '@lucide/vue'
import PlayCardImage from '@/components/play/table/PlayCardImage.vue'
import { cardImageUrl, type ImageSize } from '@/lib/api'
import { SITE_NAME } from '@/lib/seo'
import {
  cardAriaLabel,
  cardName,
  commanderCastsShown,
  counterChips,
  isCompanionInCommand,
  isFaceDownExile,
} from '@/lib/playTable'
import type { PlayCardView } from '@/lib/api/play'

// One card, anywhere on the table.
//
// **Purely presentational on purpose.** Every gesture the table understands (press, drag,
// double-click, hover preview, the context menu) is wired by whichever surface is rendering
// the card — the battlefield, the hand, a zone viewer, an opponent's board — and lands here
// as a plain fallthrough listener on the single root `<button>`. That keeps the interaction
// model in one place (`usePlayTable`) instead of smeared across a component that is mounted
// a hundred times.
//
// Three renderings, decided in this order:
//
// 1. **A back** — either because the card is face down, or because the viewer simply isn't
//    allowed to know what it is (`def: null`, which is what the server sends for someone
//    else's face-down permanent). It is drawn, never fetched: there is no "card back" image
//    in the catalog, and requesting one per card would be a hundred pointless requests.
// 2. **A text card** — an ad-hoc token typed in at the table has no printing to show, so it
//    renders as what it is: a name, a type line and a P/T inside a dashed border, which also
//    reads as "this is a token" at a glance.
// 3. **The printing** — through the catalog image proxy, asking for face 1 only when the
//    card actually has a distinct back image (a transforming card); an MDFC whose second face
//    shares the front's art would 404 a `?face=1`.
const props = withDefaults(
  defineProps<{
    card: PlayCardView
    /** Catalog game slug for the image URL (the room's, unless the def carries its own). */
    game: string
    size?: ImageSize
    /** False on an opponent's board: the card is shown, not operated. */
    interactive?: boolean
    selected?: boolean
    /** Part of a multi-selection (`usePlaySelection`): a ring in the primary colour and a tick. */
    picked?: boolean
    /** Dims the card while it is being dragged away from here. */
    dragging?: boolean
    /**
     * Draw its counters and commander tax on it. Off for a thumb too small to carry a chip (a
     * pile's tile hints at them instead — `PlayZonePile`).
     */
    marks?: boolean
    /**
     * Load the printing progressively over this (smaller, already-drawn) rendition of the same
     * face — the hover preview's `small`, since the table it was hovered on drew exactly that.
     * Absent everywhere else: a table thumbnail stays one plain `<img>` (`PlayCardImage`).
     */
    placeholderSize?: ImageSize
  }>(),
  {
    size: 'normal',
    interactive: true,
    selected: false,
    picked: false,
    dragging: false,
    marks: true,
  },
)

const def = computed(() => props.card.def)
/**
 * A face-down exiled card this viewer may look at (the server sent its def only to the one seat
 * in `visible_to`). Drawn face up — looking at it is the whole point of being allowed to — and
 * marked, so nobody mistakes it for a public card.
 */
const markedFaceDown = computed(() => isFaceDownExile(props.card) && def.value !== null)
/** A back: face down (bar the marked case), or an identity this viewer was never given. */
const back = computed(() => !def.value || (props.card.face_down && !markedFaceDown.value))
/** Rendered as text: an ad-hoc token, or a printing the catalog has no image for. */
const textCard = computed(
  () => !back.value && def.value !== null && (def.value.card_id === null || !def.value.has_image),
)

const face = computed(() => {
  const faces = def.value?.faces ?? []
  return faces[props.card.face_index] ?? faces[0] ?? null
})

function printingUrl(size: ImageSize): string | null {
  const d = def.value
  if (!d?.card_id || !d.has_image) return null
  // `back_image` is the wire's answer to "does face 1 have art of its own"; without it the
  // front image is the right picture for both faces.
  const faceParam = props.card.face_index === 1 && d.back_image ? 1 : undefined
  return cardImageUrl(d.game || props.game, d.card_id, size, faceParam)
}

const imageUrl = computed(() => printingUrl(props.size))
/** The same face at the placeholder's size, so the stand-in is never another face's art. */
const placeholderUrl = computed(() =>
  props.placeholderSize ? printingUrl(props.placeholderSize) : null,
)

/** No picture to show: the name on the muted card shape (also a progressive load that failed). */
const NAME_PLACEHOLDER =
  'bg-muted text-muted-foreground absolute inset-0 grid place-items-center p-1 text-center ' +
  'text-[0.6rem] leading-tight'

const label = computed(() => {
  const base = cardAriaLabel(props.card)
  return props.picked ? `${base}, selected` : base
})
const chips = computed(() => (props.marks ? counterChips(props.card) : []))
/**
 * The commander tax (twice its recorded casts), shown wherever the card is — never on a card
 * this viewer can't read or one face down in exile (`commanderCastsShown`), so the "Face down"
 * chip has the top-right corner to itself.
 */
const tax = computed(() => (props.marks ? 2 * commanderCastsShown(props.card) : 0))
/**
 * A companion in the command zone is labelled, so nobody reads it as a commander — on a card
 * you can operate; a pile's or a chip's thumb is too small to letter (its label still says it).
 */
const companion = computed(() => props.interactive && isCompanionInCommand(props.card))
const powerToughness = computed(() => {
  if (props.card.power_toughness) return props.card.power_toughness
  const f = face.value
  return f?.power !== null && f?.power !== undefined && f.toughness
    ? `${f.power}/${f.toughness}`
    : null
})
</script>

<template>
  <!-- A button when it can be operated, a labelled image when it cannot. Not always a button:
    a pile (`PlayZonePile`) is itself a button showing its top card, and a button inside a
    button is invalid markup that browsers resolve by dropping one of them. -->
  <component
    :is="interactive ? 'button' : 'div'"
    :type="interactive ? 'button' : undefined"
    :role="interactive ? undefined : 'img'"
    class="group relative block w-full touch-none select-none focus-visible:outline-none"
    :class="dragging ? 'opacity-40' : ''"
    :data-play-card="card.id"
    :data-play-picked="picked ? '' : undefined"
    :aria-label="label"
  >
    <!-- The whole card turns, not just its art: a tapped permanent reads as tapped from
      across the table, which is the only reason anyone taps anything. -->
    <div
      class="transition-transform duration-150 motion-reduce:transition-none"
      :class="card.tapped ? 'rotate-90' : ''"
    >
      <div
        class="shadow-card ring-offset-background relative aspect-[61/85] overflow-hidden rounded-[4.76%_/_3.42%]"
        :class="[
          picked
            ? 'ring-primary ring-[3px] ring-offset-1'
            : selected
              ? 'ring-ring ring-2 ring-offset-1'
              : '',
          interactive ? 'group-focus-visible:ring-ring group-focus-visible:ring-2' : '',
        ]"
      >
        <!-- 1. A back. -->
        <div
          v-if="back"
          class="bg-muted text-muted-foreground/70 border-border/60 absolute inset-0 flex items-center justify-center border"
        >
          <span class="rotate-[-20deg] text-[0.5rem] font-semibold tracking-[0.2em] uppercase">
            {{ SITE_NAME }}
          </span>
        </div>
        <!-- 2. A typed-in token: no printing exists, so the text is the card. -->
        <div
          v-else-if="textCard"
          class="bg-card border-muted-foreground/50 absolute inset-0 flex flex-col justify-between rounded-[4.76%_/_3.42%] border border-dashed p-1.5 text-center"
        >
          <span class="text-[0.6rem] leading-tight font-semibold">{{ cardName(card) }}</span>
          <span class="text-muted-foreground text-[0.5rem] leading-tight">
            {{ face?.type_line ?? 'Token' }}
          </span>
          <span class="text-[0.6rem] leading-none font-semibold tabular-nums">
            {{ powerToughness ?? '' }}
          </span>
        </div>
        <!-- 3. The printing — progressively where a placeholder is asked for, keyed on the image
          so a different card never inherits the last one's elements (or its art). -->
        <PlayCardImage
          v-else-if="imageUrl && placeholderUrl"
          :key="imageUrl"
          :src="imageUrl"
          :placeholder-src="placeholderUrl"
          :alt="cardName(card)"
        >
          <template #fallback>
            <div :class="NAME_PLACEHOLDER">{{ cardName(card) }}</div>
          </template>
        </PlayCardImage>
        <img
          v-else-if="imageUrl"
          :src="imageUrl"
          :alt="cardName(card)"
          loading="lazy"
          draggable="false"
          class="h-full w-full object-contain"
        />
        <div v-else :class="NAME_PLACEHOLDER">{{ cardName(card) }}</div>
      </div>
    </div>

    <!-- Counters ride the card itself rather than a tooltip: a 4/4 with three +1/+1 counters
      has to be readable while you're looking at the board, not after a hover. -->
    <div
      v-if="chips.length > 0"
      class="pointer-events-none absolute inset-x-0 bottom-0 flex flex-wrap justify-center gap-0.5 p-0.5"
      aria-hidden="true"
    >
      <span
        v-for="chip in chips"
        :key="chip.name"
        class="bg-foreground text-background rounded px-1 text-[0.55rem] leading-4 font-semibold tabular-nums"
      >
        {{ chip.name }} {{ chip.value > 0 ? `+${chip.value}` : chip.value }}
      </span>
    </div>
    <!-- The tax rides the card too, so the whole table reads it off the commander itself. -->
    <span
      v-if="tax > 0"
      class="bg-foreground text-background pointer-events-none absolute top-0.5 right-0.5 rounded px-1 text-[0.55rem] leading-4 font-semibold tabular-nums"
      aria-hidden="true"
      data-play-tax
      >Tax {{ tax }}</span
    >
    <span
      v-if="markedFaceDown"
      class="bg-warning text-warning-foreground pointer-events-none absolute top-0.5 right-0.5 rounded px-1 text-[0.5rem] font-semibold uppercase shadow-sm"
      aria-hidden="true"
      >Face down</span
    >
    <span
      v-if="picked"
      class="bg-primary text-primary-foreground pointer-events-none absolute -top-1.5 -left-1.5 z-10 grid size-4 place-items-center rounded-full shadow"
      aria-hidden="true"
    >
      <Check class="size-3" />
    </span>
    <span
      v-if="card.revealed"
      class="bg-info/15 text-info pointer-events-none absolute top-0.5 left-0.5 rounded px-1 text-[0.5rem] font-semibold uppercase"
      aria-hidden="true"
      >Revealed</span
    >
    <!-- At the foot, not the head: the head of a card is its name — unless counter chips hold
      the foot (a companion is public, so it may carry counters); then the top-left corner, which
      a companion never shares (it is not revealed from a hand, nor taxed as a commander). -->
    <span
      v-if="companion"
      class="bg-foreground/85 text-background pointer-events-none absolute w-fit rounded px-0.5 whitespace-nowrap text-[0.5rem] leading-3 font-semibold"
      :class="chips.length > 0 ? 'top-0.5 left-0.5' : 'inset-x-0 bottom-0.5 mx-auto'"
      aria-hidden="true"
      data-play-companion
      >Companion</span
    >
  </component>
</template>
