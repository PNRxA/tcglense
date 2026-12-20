<script setup lang="ts">
import { computed } from 'vue'
import {
  ArrowRightLeft,
  Eraser,
  Eye,
  ImageOff,
  Plus,
  SquareDashed,
  SquarePlus,
  Trash2,
} from '@lucide/vue'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import CardImage from '@/components/cards/CardImage.vue'
import CardModalLink from '@/components/cards/CardModalLink.vue'
import { useDetailModalLink } from '@/composables/useDetailModalLink'
import { useCurrency } from '@/composables/useCurrency'
import type { BinderReservedSlot, BinderSlot } from '@/lib/api'
import {
  ownershipChipText,
  ownershipSplitText,
  ownershipTooltip,
  type SlotOwnership,
} from '@/lib/binderOwnership'
import { slotName } from '@/lib/binderPages'

// One pocket of a binder page — every pocket the same height (card + caption row). Empty: a
// dashed pocket (the owner's opens the add-card picker aimed at it). Filled: the card, a foil
// sheen, its price, and for the owner a menu — view, move (pick it up, then click where it goes;
// or drag it there), remove. "View card" opens the shared card modal over the binder
// (`useDetailModalLink`), so the open page underneath stays put. While a card is picked up,
// every other pocket is a drop target and a click lands it there (swapping with a card already
// in it). `missing_from_collection` (owner's linked binder only) gets the warning badge. Public
// binders pass `readonly`: a filled pocket is just a link to the card (`CardModalLink` — the
// modal on a plain click, the card page as its href) — and, for a signed-in visitor, `owned`
// (the visitor's own collection, `useBinderOwnership`) adds the `success` "You own N" chip when
// they hold the printing (one line, input-transparent like the other badges, so a tap reaches
// the card link — which carries the ownership tooltip).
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
  /** The position of the card currently picked up to move, if any. */
  moving?: number | null
  busy?: boolean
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
}>()

const detail = useDetailModalLink()
const money = useCurrency()
const price = computed(() => money.formatUsd(props.pocket?.price_usd ?? null))
const card = computed(() => props.pocket?.card ?? null)
const isSource = computed(() => props.moving != null && props.moving === props.position)
const isTarget = computed(() => props.moving != null && props.moving !== props.position)
// "Slot 4" on a page, "Cover pocket 2" on the front cover (a negative position).
const label = computed(() => {
  const name = slotName(props.position)
  return name.charAt(0).toUpperCase() + name.slice(1)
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
  if (props.readonly || !props.pocket) return
  event.dataTransfer?.setData('text/plain', String(props.position))
  if (event.dataTransfer) event.dataTransfer.effectAllowed = 'move'
  emit('dragStart', props.position)
}
function onDragEnd() {
  if (props.readonly || !props.pocket) return
  emit('dragEnd')
}
function onDragOver(event: DragEvent) {
  if (!props.readonly && props.moving != null) event.preventDefault()
}
function onDrop(event: DragEvent) {
  if (props.readonly || props.moving == null) return
  event.preventDefault()
  if (props.moving !== props.position) emit('drop', props.position)
}
</script>

<template>
  <div class="relative" :data-slot-position="position" @dragover="onDragOver" @drop="onDrop">
    <!-- A card is picked up: every other pocket is a landing spot. -->
    <button
      v-if="isTarget"
      type="button"
      class="border-primary/60 bg-primary/5 hover:bg-primary/15 absolute inset-0 z-20 flex aspect-[61/85] items-center justify-center rounded-[4.76%_/_3.42%] border-2 border-dashed text-xs font-medium outline-none focus-visible:ring-2 focus-visible:ring-ring"
      :disabled="busy"
      :aria-label="`Move here — ${label}${pocket ? ' (swap)' : ''}`"
      @click="emit('drop', position)"
    >
      <span class="bg-background/90 text-foreground rounded px-1.5 py-0.5 shadow-sm">
        {{ pocket ? 'Swap' : 'Move here' }}
      </span>
    </button>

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
        <DropdownMenuContent align="center" class="w-56">
          <DropdownMenuLabel class="truncate">{{ ghost.name }}</DropdownMenuLabel>
          <DropdownMenuSeparator />
          <DropdownMenuItem @click="emit('fill', position)">
            <SquarePlus class="size-4" /> Place this card
          </DropdownMenuItem>
          <DropdownMenuItem @click="emit('add', position)">
            <Plus class="size-4" /> Put another card here
          </DropdownMenuItem>
          <DropdownMenuItem @click="emit('reserve', position)">
            <SquareDashed class="size-4" /> Reserve for another card
          </DropdownMenuItem>
          <DropdownMenuItem @click="view(ghost)">
            <Eye class="size-4" /> View card
          </DropdownMenuItem>
          <DropdownMenuSeparator />
          <DropdownMenuItem @click="emit('clear', position)">
            <Eraser class="size-4" /> Clear gap
          </DropdownMenuItem>
        </DropdownMenuContent>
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
        :draggable="!readonly"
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
          <DropdownMenuContent align="center" class="w-48">
            <DropdownMenuLabel class="truncate">{{
              card?.name ?? 'Missing card'
            }}</DropdownMenuLabel>
            <DropdownMenuSeparator />
            <DropdownMenuItem v-if="card" @click="view(card)">
              <Eye class="size-4" /> View card
            </DropdownMenuItem>
            <DropdownMenuItem @click="emit('pickUp', position)">
              <ArrowRightLeft class="size-4" /> Move…
            </DropdownMenuItem>
            <DropdownMenuItem variant="destructive" @click="emit('remove', position)">
              <Trash2 class="size-4" /> Remove from binder
            </DropdownMenuItem>
          </DropdownMenuContent>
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
