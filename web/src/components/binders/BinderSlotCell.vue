<script setup lang="ts">
import { computed } from 'vue'
import { Check, ImageOff, Plus } from '@lucide/vue'
import { DropdownMenu, DropdownMenuTrigger } from '@/components/ui/dropdown-menu'
import BinderSlotMenu from '@/components/binders/BinderSlotMenu.vue'
import CardImage from '@/components/cards/CardImage.vue'
import CardModalLink from '@/components/cards/CardModalLink.vue'
import { useDetailModalLink } from '@/composables/useDetailModalLink'
import { useCurrency } from '@/composables/useCurrency'
import type { BinderReservedSlot, BinderSlot } from '@/lib/api'
import { slotTitle, type SlotLanding } from '@/lib/binderArrange'
import {
  ownershipChipText,
  ownershipSplitText,
  ownershipTooltip,
  type SlotOwnership,
} from '@/lib/binderOwnership'
import { isCoverPosition } from '@/lib/binderPages'

// One pocket of a binder page — every pocket the same height (card + caption row). Empty: a
// dashed pocket (the owner's opens the add-card picker aimed at it). Filled: the card, a foil
// sheen, its price, and for the owner a menu (`BinderSlotMenu`) — view, move (pick it up, then
// click where it goes; or drag it there), remove, and on a page slot the rearranging shortcuts.
// "View card" opens the shared card modal over the binder (`useDetailModalLink`), so the open
// page underneath stays put. While a landing spot is being picked (a card picked up, a shift's
// target, a selected block's), the spread hands each pocket its `landing` — the word and the
// accessible name of what a click there does (swap, move, insert, shift) — and a click lands it.
// In rearrange mode a page pocket is `selectable`: one button over the whole pocket toggles it
// (`aria-pressed`, a ring and a check when `selected`), and nothing under it reacts; while a
// landing spot is being picked it is `frozen` (inert, not dimmed — only a landing overlay acts);
// a cover pocket is `locked` then (dimmed, inert). `missing_from_collection` (owner's linked
// binder only) gets the warning badge. Public binders pass `readonly`: a filled pocket is just a
// link to the card (`CardModalLink` — the modal on a plain click, the card page as its href) —
// and, for a signed-in visitor, `owned` (the visitor's own collection, `useBinderOwnership`)
// adds the `success` "You own N" chip when they hold the printing (one line, input-transparent
// like the other badges, so a tap reaches the card link — which carries the ownership tooltip).
// Reserved (a gap — an import's, or one the owner reserved; owner only — the public read
// carries none, so never an `owned` chip): a dimmed, greyed ghost of the card it waits for, in
// a dashed pocket, numbered — its menu places that card here (the normal placement flow), puts
// another card here instead, re-reserves the gap for another card, views it, or clears it. A gap
// the collection has a free copy for (`reserved.fill_copy`, the server's dry run of "Fill N
// gaps"; linked binders only, whichever way the gap was made) gets a success-toned border and an
// "In collection" chip.
const props = defineProps<{
  game: string
  position: number
  pocket?: BinderSlot
  /** The gap reserved here — an import's or the owner's (only ever on an empty pocket). */
  reserved?: BinderReservedSlot
  readonly?: boolean
  /** The position of the card currently picked up to move, if any (its pocket is dimmed). */
  moving?: number | null
  /** This pocket is a landing spot for what is being placed: the overlay's word and name. */
  landing?: SlotLanding | null
  busy?: boolean
  /** Rearrange mode: a click toggles this pocket's selection instead of its menu or picker. */
  selectable?: boolean
  selected?: boolean
  /** Rearrange mode on a pocket that can't be selected (the cover): dimmed and inert. */
  locked?: boolean
  /** A rearranging landing spot is being picked: the contents are inert (no menu, add button
   * or drag) but not dimmed — only the landing overlay, where there is one, takes a click. */
  frozen?: boolean
  /** The viewer's copies of this slot's printing (someone else's public binder only). */
  owned?: SlotOwnership
}>()
const emit = defineEmits<{
  add: [position: number]
  remove: [position: number]
  pickUp: [position: number]
  /** A drag picks the card up without toggling (the menu's "Move…" toggles). */
  dragStart: [position: number]
  /** The drag is over — dropped (the drop has already landed it) or cancelled. */
  dragEnd: []
  drop: [position: number]
  /** Place the reserved card into its gap. */
  fill: [position: number]
  /** Clear the gap (the pocket becomes plain empty). */
  clear: [position: number]
  /** Re-reserve the gap for another card (the picker, in gap mode). */
  reserve: [position: number]
  /** Pick where this pocket and everything after it should move to. */
  shiftFrom: [position: number]
  /** Open an empty pocket here (this one and everything after it move along one). */
  insertPocket: [position: number]
  /** Empty this pocket and close it up. */
  closeUp: [position: number]
  /** Rearrange mode: toggle this pocket's selection (`range`: Shift was held). */
  toggle: [position: number, range: boolean]
}>()

const detail = useDetailModalLink()
const money = useCurrency()
const price = computed(() => money.formatUsd(props.pocket?.price_usd ?? null))
const card = computed(() => props.pocket?.card ?? null)
const isSource = computed(() => props.moving != null && props.moving === props.position)
// "Slot 4" on a page, "Cover pocket 2" on the front cover (a negative position).
const label = computed(() => slotTitle(props.position))
const arrangeable = computed(() => !isCoverPosition(props.position))
// Nothing under the selection button (or a locked or frozen pocket) takes a click, a key or a
// drag.
const inert = computed(() => props.selectable || props.locked || props.frozen)
const selectAria = computed(() => {
  const what = props.pocket
    ? (card.value?.name ?? 'Missing card')
    : ghost.value
      ? `Gap for ${ghostLabel.value}`
      : 'Empty pocket'
  return `Select ${label.value} — ${what}`
})
const ghost = computed(() => (props.pocket ? null : (props.reserved?.card ?? null)))
// "View card": the filled pocket's card, or the card a reserved gap waits for, in the modal.
function view(target: { id: string } | null) {
  if (target) detail.open('card', props.game, target.id)
}
const ghostLabel = computed(() =>
  ghost.value ? `#${ghost.value.collector_number} ${ghost.value.name}` : '',
)
const fillable = computed(() => !!ghost.value && !!props.reserved?.fill_copy)
const ghostAria = computed(
  () =>
    `Gap for ${ghostLabel.value} — ${label.value}${fillable.value ? ', in your collection' : ''}, actions`,
)
const FILLABLE_TITLE = 'A free copy is in your collection — "Fill gaps" places it here.'
const ownedChip = computed(() => {
  const own = props.owned
  if (!own || own.owned < 1) return null
  return {
    text: ownershipChipText(own),
    split: ownershipSplitText(own),
    title: ownershipTooltip(own),
  }
})

function onDragStart(event: DragEvent) {
  if (props.readonly || !props.pocket || inert.value) return
  event.dataTransfer?.setData('text/plain', String(props.position))
  if (event.dataTransfer) event.dataTransfer.effectAllowed = 'move'
  emit('dragStart', props.position)
}
function onDragEnd() {
  if (props.readonly || !props.pocket) return
  emit('dragEnd')
}
// A drag lands only on a landing spot (never the card's own pocket, which has none).
function onDragOver(event: DragEvent) {
  if (!props.readonly && props.moving != null && props.landing) event.preventDefault()
}
function onDrop(event: DragEvent) {
  if (props.readonly || props.moving == null || !props.landing) return
  event.preventDefault()
  emit('drop', props.position)
}
</script>

<template>
  <div class="relative" :data-slot-position="position" @dragover="onDragOver" @drop="onDrop">
    <!-- Something is being placed and this pocket is a landing spot for it. -->
    <button
      v-if="landing"
      type="button"
      class="border-primary/60 bg-primary/5 hover:bg-primary/15 absolute inset-0 z-20 flex aspect-[61/85] items-center justify-center rounded-[4.76%_/_3.42%] border-2 border-dashed text-xs font-medium outline-none focus-visible:ring-2 focus-visible:ring-ring"
      :disabled="busy"
      :aria-label="landing.aria"
      data-landing
      @click="emit('drop', position)"
    >
      <span class="bg-background/90 text-foreground rounded px-1.5 py-0.5 text-center shadow-sm">
        {{ landing.label }}
      </span>
    </button>
    <!-- Rearrange mode: the whole pocket is one selection toggle. -->
    <button
      v-else-if="selectable"
      type="button"
      class="absolute inset-0 z-10 aspect-[61/85] rounded-[4.76%_/_3.42%] outline-none focus-visible:ring-2 focus-visible:ring-ring"
      :class="
        selected
          ? 'bg-primary/15 ring-primary ring-3 ring-offset-2 ring-offset-card'
          : 'hover:bg-primary/10 hover:ring-primary/50 hover:ring-2'
      "
      :aria-pressed="selected ? 'true' : 'false'"
      :aria-label="selectAria"
      :disabled="busy"
      data-select
      @click="emit('toggle', position, $event.shiftKey)"
    >
      <span
        v-if="selected"
        class="bg-primary text-primary-foreground absolute top-1 right-1 flex size-5 items-center justify-center rounded-full shadow-sm"
        aria-hidden="true"
      >
        <Check class="size-3.5" />
      </span>
    </button>

    <!-- Selected while a landing spot is picked: the ring stays, the toggle doesn't. -->
    <div
      v-else-if="selected"
      class="ring-primary ring-offset-card pointer-events-none absolute inset-0 z-10 aspect-[61/85] rounded-[4.76%_/_3.42%] ring-3 ring-offset-2"
      aria-hidden="true"
    />

    <div :inert="inert || undefined" :class="locked ? 'opacity-50' : ''">
      <!-- Reserved pocket: a ghost of the card that goes here. -->
      <template v-if="ghost">
        <DropdownMenu v-if="!readonly">
          <DropdownMenuTrigger
            class="block w-full rounded-[4.76%_/_3.42%] outline-none focus-visible:ring-2 focus-visible:ring-ring"
            :aria-label="ghostAria"
            :title="fillable ? FILLABLE_TITLE : undefined"
            data-reserved
            :data-fillable="fillable ? '' : undefined"
          >
            <div
              class="relative rounded-[4.76%_/_3.42%] border border-dashed"
              :class="fillable ? 'border-success border-2' : 'border-muted-foreground/50'"
            >
              <div class="opacity-30 grayscale transition hover:opacity-60">
                <CardImage
                  :game="game"
                  :id="ghost.id"
                  :name="ghost.name"
                  :has-image="ghost.has_image"
                />
              </div>
              <span
                class="bg-background/90 text-muted-foreground pointer-events-none absolute top-1 left-1 rounded px-1 text-[0.6rem] font-semibold tabular-nums shadow-sm"
                >#{{ ghost.collector_number }}</span
              >
              <span
                v-if="fillable"
                class="bg-success text-success-foreground pointer-events-none absolute inset-x-1 bottom-1 truncate rounded px-1 text-center text-[0.6rem] font-semibold shadow-sm"
                data-testid="binder-slot-fillable"
                aria-hidden="true"
                >In collection</span
              >
            </div>
          </DropdownMenuTrigger>
          <BinderSlotMenu
            kind="gap"
            :title="ghost.name"
            can-view
            :arrangeable="arrangeable"
            @fill="emit('fill', position)"
            @add="emit('add', position)"
            @reserve="emit('reserve', position)"
            @view="view(ghost)"
            @clear="emit('clear', position)"
            @shift-from="emit('shiftFrom', position)"
            @insert-pocket="emit('insertPocket', position)"
            @close-up="emit('closeUp', position)"
          />
        </DropdownMenu>
        <div
          v-else
          class="aspect-[61/85] rounded-[4.76%_/_3.42%] border border-dashed opacity-60"
          aria-hidden="true"
        />
      </template>

      <!-- Empty pocket. -->
      <template v-else-if="!pocket">
        <button
          v-if="!readonly"
          type="button"
          class="text-muted-foreground hover:border-primary/60 hover:text-foreground flex aspect-[61/85] w-full items-center justify-center rounded-[4.76%_/_3.42%] border border-dashed outline-none focus-visible:ring-2 focus-visible:ring-ring"
          :aria-label="`Add a card to ${label}`"
          @click="emit('add', position)"
        >
          <Plus class="size-5" aria-hidden="true" />
        </button>
        <div
          v-else
          class="aspect-[61/85] rounded-[4.76%_/_3.42%] border border-dashed opacity-60"
          aria-hidden="true"
        />
      </template>

      <template v-else>
        <div
          class="relative"
          :class="
            isSource ? 'ring-primary rounded-[4.76%_/_3.42%] opacity-50 ring-2 ring-offset-2' : ''
          "
          :draggable="!readonly && !inert"
          @dragstart="onDragStart"
          @dragend="onDragEnd"
        >
          <CardModalLink
            v-if="readonly && card"
            :game="game"
            :id="card.id"
            :title="ownedChip?.title"
            class="block rounded-[4.76%_/_3.42%] outline-none focus-visible:ring-2 focus-visible:ring-ring"
          >
            <CardImage :game="game" :id="card.id" :name="card.name" :has-image="card.has_image" />
          </CardModalLink>
          <DropdownMenu v-else-if="!readonly">
            <DropdownMenuTrigger
              class="block w-full rounded-[4.76%_/_3.42%] outline-none focus-visible:ring-2 focus-visible:ring-ring"
              :aria-label="`${card?.name ?? 'Missing card'} — ${label}, actions`"
            >
              <CardImage
                v-if="card"
                :game="game"
                :id="card.id"
                :name="card.name"
                :has-image="card.has_image"
              />
              <div
                v-else
                class="bg-muted text-muted-foreground flex aspect-[61/85] flex-col items-center justify-center gap-1 rounded-[4.76%_/_3.42%] p-2 text-center text-[0.7rem]"
              >
                <ImageOff class="size-5" aria-hidden="true" />
                No longer in the catalog
              </div>
            </DropdownMenuTrigger>
            <BinderSlotMenu
              kind="card"
              :title="card?.name ?? 'Missing card'"
              :can-view="!!card"
              :arrangeable="arrangeable"
              @view="view(card)"
              @pick-up="emit('pickUp', position)"
              @remove="emit('remove', position)"
              @shift-from="emit('shiftFrom', position)"
              @insert-pocket="emit('insertPocket', position)"
              @close-up="emit('closeUp', position)"
            />
          </DropdownMenu>
          <div
            v-else
            class="bg-muted text-muted-foreground flex aspect-[61/85] items-center justify-center rounded-[4.76%_/_3.42%] p-2 text-center text-[0.7rem]"
          >
            No longer in the catalog
          </div>

          <!-- Foil sheen over the art, in the foil token. -->
          <div
            v-if="pocket.foil"
            class="from-foil/35 to-foil/25 pointer-events-none absolute inset-0 rounded-[4.76%_/_3.42%] bg-gradient-to-br via-transparent mix-blend-overlay"
            aria-hidden="true"
          />
          <div class="pointer-events-none absolute inset-x-1 top-1 flex flex-wrap gap-1">
            <span
              v-if="pocket.foil"
              class="bg-background/90 text-foil rounded px-1 text-[0.6rem] font-semibold uppercase shadow-sm"
              >Foil</span
            >
            <span
              v-if="pocket.missing_from_collection"
              class="bg-warning text-warning-foreground rounded px-1 text-[0.6rem] font-semibold shadow-sm"
              title="Your collection doesn't hold this copy — your linked binders have more copies than you own."
              >Not in collection</span
            >
            <span
              v-if="ownedChip"
              class="bg-success text-success-foreground max-w-full min-w-0 truncate rounded px-1 text-[0.6rem] font-semibold shadow-sm"
              data-testid="binder-slot-owned"
              >{{ ownedChip.text }}<span class="sr-only">: {{ ownedChip.split }}</span></span
            >
          </div>
        </div>
      </template>
    </div>

    <!-- The caption row — on an empty pocket too (blank), so every pocket is one height and
         the two pages of a spread line up whatever they hold. -->
    <p
      class="text-muted-foreground mt-1 flex items-center justify-between gap-1 px-0.5 text-[0.7rem]"
      :aria-hidden="pocket ? undefined : 'true'"
    >
      <span v-if="ghost && !readonly" class="truncate italic" :title="ghostLabel">{{
        ghostLabel
      }}</span>
      <template v-else-if="pocket">
        <span class="truncate" :title="card?.name">{{ card?.name ?? '—' }}</span>
        <span v-if="price" class="shrink-0 tabular-nums">{{ price }}</span>
      </template>
      <span v-else>&nbsp;</span>
    </p>
  </div>
</template>
