<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { ChevronDown, ChevronUp, MoreHorizontal } from '@lucide/vue'
import { Dialog, DialogContent, DialogDescription, DialogTitle } from '@/components/ui/dialog'
import { Button } from '@/components/ui/button'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { Input } from '@/components/ui/input'
import PlayCard from '@/components/play/table/PlayCard.vue'
import PlayCardMenu from '@/components/play/table/PlayCardMenu.vue'
import PlaySelectionBar from '@/components/play/table/PlaySelectionBar.vue'
import PlayZoneVerbs from '@/components/play/table/PlayZoneVerbs.vue'
import PlayCardCounterControls from '@/components/play/table/PlayCardCounterControls.vue'
import PlayZoneRandomPick from '@/components/play/table/PlayZoneRandomPick.vue'
import { usePlayTableContext } from '@/composables/usePlayTable'
import { usePlayPeek } from '@/composables/usePlayPeek'
import {
  cardName,
  faceDownLookLabel,
  isFaceDownExile,
  isPublicZone,
  zoneLabel,
} from '@/lib/playTable'
import type { PlayCardView, PlayPlacement, PlayZone } from '@/lib/api/play'

// Looking through a pile — four jobs that are the same dialog.
//
// 1. **A public zone** (anyone's graveyard, exile or command zone; my own hand). A list, every
//    card carrying its context menu — the owner's the full one, anyone else's "Make a token
//    copy" (and a Copy button, so touch needs no long press).
// 2. **The top of my library** (`look_top`). Order is the whole point — a scry or a Brainstorm
//    is "these three, in *this* order" — so the list is reorderable and ends in one explicit
//    "put them back in this order" (`reorder_top`) — or, for the other half of Magic's
//    commonest instruction ("…put the rest on the bottom of your library in a random order"),
//    "bottom in random order" (`bottom_random`: the server draws the order, so the player
//    neither picks nor learns it). Cards can also be pulled straight out to hand / battlefield
//    / graveyard / bottom one at a time; the rest of the look stays usable after each.
//    The four commonest moves are buttons; the rest (exile face up or face down, play face
//    down, N-th from the top) sit behind a per-card "more" menu, so a card's row stays two
//    short lines on a phone instead of eight buttons wrapping into a column taller than the
//    card. "Exile face down" leaves the card in my exile with only me allowed to look.
// 3. **Searching my library** (`search_library`). The whole library by name with a filter, each
//    card movable. It ends with a shuffle reminder rather than an automatic shuffle: the
//    engine enforces nothing, and silently reordering someone's library would be worse than
//    trusting them to press the button. That button shuffles **and closes**: the shuffle
//    clears the server's peek, so every card still listed would be refused if pressed.
// 4. **A revealed library top** (`library_top`, a `zone` view of `library`). The cards every
//    viewer can see on top of a seat's library, top first. Read-only for anyone else's; on my
//    own each card gets the look's per-card moves — the engine lets an owner move a revealed
//    card without a peek. The list is the store's, so a card that stops being shown simply
//    leaves it, and the engine closes the viewer when the last one goes.
//
// My **sideboard** is case 1 too — its cards are only ever sent to me, so it is never someone
// else's to open — with the same two buttons ("Play" and "Hand", a Wish) and the rest of the
// moves on the card's own menu.
//
// A peek is private and one-shot; closing the dialog is what consumes it (`clearPeek`), which
// is why every exit funnels through `table.closeViewer()`. The lists behind cases 2 and 3 —
// and how they stay true when the server's peek goes stale — are `usePlayPeek`'s.
const table = usePlayTableContext()
const session = usePlayPeek(table)
const { peek, ordered, pulled, stale } = session

const filter = ref('')

const state = computed(() => table.viewer.value)
const open = computed(() => state.value !== null)

const isPeek = computed(() => state.value?.kind === 'peek' && peek.value !== null)
const isLookTop = computed(() => isPeek.value && peek.value?.kind === 'look_top')

watch(peek, () => {
  filter.value = ''
})

const zoneCards = computed<PlayCardView[]>(() => {
  const current = state.value
  if (!current || current.kind !== 'zone') return []
  return table.store.cardsIn(current.seatId, current.zone) as PlayCardView[]
})

const searchCards = computed<PlayCardView[]>(() => {
  const needle = filter.value.trim().toLowerCase()
  const cards = [...(peek.value?.cards ?? [])].sort((a, b) =>
    cardName(a).localeCompare(cardName(b)),
  )
  const remaining = cards.filter((card) => !pulled.value.has(card.id))
  if (!needle) return remaining
  return remaining.filter((card) => cardName(card).toLowerCase().includes(needle))
})

const cards = computed<PlayCardView[]>(() => {
  if (!isPeek.value) return zoneCards.value
  return isLookTop.value ? ordered.value : searchCards.value
})

const title = computed(() => {
  const current = state.value
  if (!current) return ''
  if (current.kind === 'peek') {
    return isLookTop.value ? 'Top of your library' : 'Search your library'
  }
  const seat = table.store.seatById(current.seatId)
  const owner = seat && seat.id !== table.store.mySeatId ? `${seat.name}'s ` : 'Your '
  if (current.zone === 'library') {
    const whose = seat && seat.id !== table.store.mySeatId ? `${seat.name}'s` : 'your'
    return `Revealed on top of ${whose} library`
  }
  return `${owner}${zoneLabel(current.zone).toLowerCase()}`
})

const ownZone = computed(() => {
  const current = state.value
  return current?.kind === 'zone' && current.seatId === table.store.mySeatId
})

const viewerZone = computed<PlayZone>(() =>
  state.value?.kind === 'zone' ? state.value.zone : 'library',
)

/** My own revealed library top: its cards move like a look's (`move_library_card`). */
const ownRevealedTop = computed(() => ownZone.value && viewerZone.value === 'library')
/** One of my own public piles, whose cards carry their ordinary menu and buttons. */
const ownPublicZone = computed(() => ownZone.value && viewerZone.value !== 'library')
/** Cards still in my library, which move through `move_library_card`. */
const libraryMoves = computed(() => isPeek.value || ownRevealedTop.value)
/**
 * A pile whose cards carry their context menu: any public zone (the owner's the full menu,
 * anyone else's "Make a token copy") and my own hand or sideboard — never a peek, and never a
 * revealed library top, which is readable but not a zone a copy comes out of (the engine
 * answers `wrong_zone`); my own top's moves are the look's buttons instead.
 */
const cardMenu = computed(() => !isPeek.value && viewerZone.value !== 'library')

function putBack() {
  // Nothing to send while the table can't act — and keep the look open rather than throw it away.
  if (!session.canMove.value) return
  // Only the cards still on top: `ordered` has already dropped whatever was pulled out, and
  // an empty list is nothing to say at all.
  const ids = ordered.value.map((card) => card.id)
  if (ids.length > 0) table.send({ type: 'reorder_top', cards: ids })
  table.closeViewer()
}

function bottomRandom() {
  if (!session.canMove.value) return
  // The same "what is still listed" as `putBack`; the order is the server's to draw.
  const ids = ordered.value.map((card) => card.id)
  if (ids.length > 0) table.send({ type: 'bottom_random', cards: ids })
  table.closeViewer()
}

/**
 * Move a card out of one of my own public zones (graveyard / exile / command).
 *
 * Touch's route to "cast my commander": the rail's command tile opens this viewer, and these
 * are the two things you do from here. On a mouse the context menu already offered them; a
 * finger has no hover and no right-click without a deliberate long press, so they get buttons.
 */
function take(card: PlayCardView, zone: PlayZone) {
  if (zone === 'battlefield') table.playCard(card)
  else table.moveCard(card, zone)
  table.closeViewer()
}

/**
 * Whether a card gets the owner's two buttons (Play / Hand): anything in my own pile, plus a
 * face-down card in someone else's exile that I am the one allowed to look at (Gonti, Hostage
 * Taker's like) — the engine lets that seat move it, turn it up or hand the look on.
 */
function buttons(card: PlayCardView): boolean {
  if (ownPublicZone.value) return true
  return cardMenu.value && isFaceDownExile(card) && table.mayActOn(card)
}

/** "Only Ana may look" under a face-down exiled card: who may look is public, what it is isn't. */
function lookLabel(card: PlayCardView): string {
  return faceDownLookLabel(card, table.store.mySeatId, table.store.seats)
}

/** A card I don't own goes back to its owner's hand, whoever moves it. */
function handLabel(card: PlayCardView): string {
  return card.owner === table.store.mySeatId ? 'Hand' : "Owner's hand"
}

function turnFaceUp(card: PlayCardView) {
  table.runMenuAction('face_up', card)
}

/** Whether a card in someone else's pile offers a token copy (the menu's own rule). */
function copyable(card: PlayCardView): boolean {
  return table.menuFor(card, viewerZone.value).some((action) => action.id === 'clone')
}

function copy(card: PlayCardView) {
  table.runMenuAction('clone', card)
  table.closeViewer()
}

/** "Search, then shuffle": the search is over once the library is shuffled. */
function shuffleAndClose() {
  if (!table.canAct.value) return
  table.shuffle()
  table.closeViewer()
}

/** The four ways out of a peek, one button each per card. */
const PULLS: { label: string; zone: PlayZone; placement: PlayPlacement | null }[] = [
  { label: 'Hand', zone: 'hand', placement: null },
  { label: 'Play', zone: 'battlefield', placement: null },
  { label: 'Bin', zone: 'graveyard', placement: 'top' },
  { label: 'Bottom', zone: 'library', placement: 'bottom' },
]

/**
 * Put a card back N-th from the top — the same prompt as every other "N-th from the top…".
 *
 * In a look at the top, a position inside the listed cards is just a reorder: those cards
 * *are* the top of the library, so sending the move would leave the card among them while
 * the list dropped it, and the closing `reorder_top` / `bottom_random` (which must name exactly
 * the current top cards) would be refused. So it moves locally, like the arrows, and "put back
 * in this order" carries it. Deeper than the list, it really leaves the looked-at range: send
 * it, and the cards still listed remain exactly the top ones.
 *
 * The search and the revealed-top viewer have no put-back to keep consistent (the search's
 * one follow-up is a shuffle, which any position survives), so they always send the move.
 */
function pullNth(card: PlayCardView) {
  if (!session.canMove.value) return
  const placement = table.askFromTop()
  if (placement === null || typeof placement !== 'object') return
  const position = placement.from_top
  if (isLookTop.value && position <= ordered.value.length) {
    const rest = ordered.value.filter((entry) => entry.id !== card.id)
    rest.splice(position - 1, 0, card)
    ordered.value = rest
    return
  }
  session.pull(card, 'library', placement)
}

/**
 * A click on one of my own pile's cards: a modifier click (or any click in select mode) picks
 * it into the selection, so a graveyard's five creatures go back in one `move_cards`.
 */
function onCardClick(event: MouseEvent, card: PlayCardView) {
  // Only my own public piles: a revealed library top stays peek-only, and the selection
  // itself refuses what it may not hold (the sideboard, anything not mine).
  if (!ownPublicZone.value || isPeek.value) return
  const modifier = event.shiftKey || event.ctrlKey || event.metaKey
  if (modifier || table.selection.touchMode.value) table.selection.toggle(card)
}

// A pile's selection lives only as long as the pile is on screen: once the viewer closes there
// is nothing left showing which of the graveyard's cards are picked.
watch(open, (isOpen) => {
  const zone = table.selection.zone.value
  if (!isOpen && zone !== null && zone !== 'battlefield' && zone !== 'hand') {
    table.selection.clear()
  }
})

/** Whether the selection bar belongs in this dialog: a selection in the zone being shown. */
const showsSelection = computed(
  () =>
    ownPublicZone.value &&
    !isPeek.value &&
    table.selection.showBar.value &&
    (table.selection.zone.value === null || table.selection.zone.value === viewerZone.value),
)

/** A graveyard or exile on view — anyone's: where "pick a card at random" is offered. */
const randomPile = computed(() => {
  const current = state.value
  if (current?.kind !== 'zone') return null
  if (current.zone !== 'graveyard' && current.zone !== 'exile') return null
  return { seatId: current.seatId, zone: current.zone }
})

function onOpenChange(value: boolean) {
  if (!value) table.closeViewer()
}
</script>

<template>
  <Dialog :open="open" @update:open="onOpenChange">
    <DialogContent
      anchor="top"
      class="bg-background flex max-h-[85dvh] w-[min(94vw,60rem)] flex-col rounded-xl border p-5 shadow-xl"
    >
      <DialogTitle>{{ title }}</DialogTitle>
      <DialogDescription>
        <template v-if="isLookTop">
          Put them back in the order you leave them in, put them on the bottom in a random order, or
          pull one out first.
        </template>
        <template v-else-if="isPeek">
          Everything in your library. Take what you need, then shuffle.
        </template>
        <template v-else-if="viewerZone === 'library'">
          Showing to the whole table, top card first.
        </template>
        <template v-else>
          {{ cards.length }} {{ cards.length === 1 ? 'card' : 'cards' }}.
          <template v-if="viewerZone === 'sideboard'">Only you can see them.</template>
        </template>
      </DialogDescription>

      <div
        v-if="isPeek && stale"
        class="bg-warning/15 text-warning mt-3 flex flex-wrap items-center gap-2 rounded-md px-3 py-2 text-sm"
        role="status"
        data-play-peek-stale
      >
        <span class="min-w-0 flex-1">
          Your library changed since you looked, so these cards may not be where they were.
        </span>
        <Button
          size="sm"
          variant="outline"
          :disabled="!table.canAct.value"
          @click="session.lookAgain()"
        >
          {{ isLookTop ? 'Look again' : 'Search again' }}
        </Button>
      </div>

      <Input
        v-if="isPeek && !isLookTop"
        v-model="filter"
        class="mt-3"
        placeholder="Filter by name"
        aria-label="Filter by name"
      />

      <div class="mt-4 min-h-0 flex-1 overflow-y-auto">
        <p v-if="cards.length === 0" class="text-muted-foreground text-sm">Nothing here.</p>
        <ul
          v-else
          class="grid grid-cols-[repeat(auto-fill,minmax(6rem,1fr))] gap-3"
          :class="isLookTop ? 'sm:grid-cols-[repeat(auto-fill,minmax(8rem,1fr))]' : ''"
        >
          <li v-for="(card, index) in cards" :key="card.id" class="space-y-1">
            <PlayCardMenu v-if="cardMenu" :card="card" :zone="viewerZone">
              <PlayCard
                :card="card"
                :game="table.store.game"
                size="small"
                :picked="ownPublicZone && table.selection.has(card.id)"
                @click="(event: MouseEvent) => onCardClick(event, card)"
              />
            </PlayCardMenu>
            <PlayCard v-else :card="card" :game="table.store.game" size="small" />
            <p
              v-if="isFaceDownExile(card)"
              class="text-muted-foreground text-center text-[0.65rem] leading-tight"
            >
              {{ lookLabel(card) }}
            </p>

            <!-- My own public pile: its counters and a commander's casts, as steppers — never
                 in my hand, sideboard or revealed library top (the engine answers
                 `wrong_zone`), and never on a face-down exiled card, which takes neither (the
                 engine refuses both for every seat, its looker included). -->
            <PlayCardCounterControls
              v-if="ownZone && !isPeek && isPublicZone(viewerZone) && !isFaceDownExile(card)"
              :card="card"
            />

            <!-- My own pile (or a face-down exiled card I may act on): the two moves worth a
                 button, so touch never needs the menu. -->
            <div v-if="buttons(card)" class="flex flex-wrap justify-center gap-1">
              <Button
                variant="ghost"
                size="sm"
                class="px-1.5"
                :disabled="!table.canAct.value"
                @click="take(card, 'battlefield')"
              >
                {{ viewerZone === 'command' ? 'Cast' : 'Play' }}
              </Button>
              <Button
                variant="ghost"
                size="sm"
                class="px-1.5"
                :disabled="!table.canAct.value"
                @click="take(card, 'hand')"
              >
                {{ handLabel(card) }}
              </Button>
              <Button
                v-if="isFaceDownExile(card)"
                variant="ghost"
                size="sm"
                class="px-1.5"
                :disabled="!table.canAct.value"
                @click="turnFaceUp(card)"
              >
                Face up
              </Button>
            </div>

            <!-- Someone else's pile: the one thing I may do with their card is copy it. -->
            <div v-else-if="!ownZone && cardMenu && copyable(card)" class="flex justify-center">
              <Button variant="ghost" size="sm" class="px-1.5" @click="copy(card)">Copy</Button>
            </div>

            <template v-if="libraryMoves">
              <div v-if="isLookTop" class="flex justify-center gap-1">
                <Button
                  variant="outline"
                  size="icon-sm"
                  :disabled="index === 0 || !session.canMove.value"
                  :aria-label="`Move ${cardName(card)} up`"
                  @click="session.moveUp(index, -1)"
                >
                  <ChevronUp class="size-4" />
                </Button>
                <Button
                  variant="outline"
                  size="icon-sm"
                  :disabled="index === cards.length - 1 || !session.canMove.value"
                  :aria-label="`Move ${cardName(card)} down`"
                  @click="session.moveUp(index, 1)"
                >
                  <ChevronDown class="size-4" />
                </Button>
              </div>
              <div class="flex flex-wrap justify-center gap-1">
                <Button
                  v-for="move in PULLS"
                  :key="move.label"
                  variant="ghost"
                  size="sm"
                  class="px-1.5"
                  :disabled="!session.canMove.value"
                  @click="session.pull(card, move.zone, move.placement)"
                >
                  {{ move.label }}
                </Button>
                <DropdownMenu>
                  <DropdownMenuTrigger as-child>
                    <Button
                      variant="ghost"
                      size="icon-sm"
                      :disabled="!session.canMove.value"
                      :aria-label="`More for ${cardName(card)}`"
                    >
                      <MoreHorizontal class="size-4" />
                    </Button>
                  </DropdownMenuTrigger>
                  <DropdownMenuContent align="end">
                    <DropdownMenuItem @select="session.pull(card, 'exile', 'top')">
                      Exile
                    </DropdownMenuItem>
                    <!-- Only I may look at it once it is there (the server sets `visible_to`). -->
                    <DropdownMenuItem @select="session.pull(card, 'exile', 'top', true)">
                      Exile face down
                    </DropdownMenuItem>
                    <DropdownMenuItem @select="session.pull(card, 'battlefield', null, true)">
                      Play face down
                    </DropdownMenuItem>
                    <DropdownMenuItem @select="pullNth(card)">N-th from the top…</DropdownMenuItem>
                  </DropdownMenuContent>
                </DropdownMenu>
              </div>
            </template>
          </li>
        </ul>
      </div>

      <div v-if="showsSelection" class="mt-3">
        <PlaySelectionBar inline />
      </div>

      <div class="mt-4 flex flex-wrap items-center justify-end gap-2">
        <!-- The pile's own whole-zone menu and its random pick share the footer's left edge. -->
        <div
          v-if="(ownZone && !isPeek && viewerZone === 'graveyard') || randomPile"
          class="mr-auto flex flex-wrap items-center gap-2"
        >
          <PlayZoneVerbs
            v-if="ownZone && !isPeek && viewerZone === 'graveyard'"
            source="graveyard"
            label="Whole graveyard…"
          />
          <PlayZoneRandomPick
            v-if="randomPile"
            :seat-id="randomPile.seatId"
            :zone="randomPile.zone"
            :cards="cards"
          />
        </div>
        <p v-if="isPeek && !isLookTop" class="text-warning mr-auto text-xs">
          Remember to shuffle when you're done.
        </p>
        <Button
          v-if="isPeek && !isLookTop"
          variant="outline"
          :disabled="!table.canAct.value"
          @click="shuffleAndClose"
        >
          Shuffle &amp; close
        </Button>
        <Button
          v-if="isLookTop"
          variant="outline"
          :disabled="!session.canMove.value"
          @click="bottomRandom"
        >
          Bottom in random order
        </Button>
        <Button v-if="isLookTop" :disabled="!session.canMove.value" @click="putBack">
          Put back in this order
        </Button>
        <Button variant="outline" @click="table.closeViewer()">Done</Button>
      </div>
    </DialogContent>
  </Dialog>
</template>
