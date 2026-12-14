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
import { usePlayTableContext } from '@/composables/usePlayTable'
import { cardName, zoneLabel } from '@/lib/playTable'
import type { PlayCardView, PlayPlacement, PlayZone } from '@/lib/api/play'

// Looking through a pile — four jobs that are the same dialog.
//
// 1. **A public zone** (anyone's graveyard, exile or command zone; my own hand). A list, with
//    the owner's own cards carrying their normal context menu.
// 2. **The top of my library** (`look_top`). Order is the whole point — a scry or a Brainstorm
//    is "these three, in *this* order" — so the list is reorderable and ends in one explicit
//    "put them back in this order" (`reorder_top`) — or, for the other half of Magic's
//    commonest instruction ("…put the rest on the bottom of your library in a random order"),
//    "bottom in random order" (`bottom_random`: the server draws the order, so the player
//    neither picks nor learns it). Cards can also be pulled straight out to hand / battlefield
//    / graveyard / bottom one at a time; the rest of the look stays usable after each.
//    The four commonest moves are buttons; the rest (exile, face down, N-th from the top) sit
//    behind a per-card "more" menu, so a card's row stays two short lines on a phone instead
//    of seven buttons wrapping into a column taller than the card.
// 3. **Searching my library** (`search_library`). The whole library by name with a filter, each
//    card movable. It ends with a shuffle reminder rather than an automatic shuffle: the
//    engine enforces nothing, and silently reordering someone's library would be worse than
//    trusting them to press the button.
//
// 4. **A revealed library top** (`library_top`, a `zone` view of `library`). The cards every
//    viewer can see on top of a seat's library, top first. Read-only for anyone else's; on my
//    own each card gets the look's per-card moves — the engine lets an owner move a revealed
//    card without a peek. The list is the store's, so a card that stops being shown simply
//    leaves it, and the engine closes the viewer when the last one goes.
//
// A peek is private and one-shot; closing the dialog is what consumes it (`clearPeek`), which
// is why every exit funnels through `table.closeViewer()`.
const table = usePlayTableContext()

const filter = ref('')
/** The peek's cards in the order the player has arranged them (case 2). */
const ordered = ref<PlayCardView[]>([])
/**
 * Cards pulled out of this peek while it was open.
 *
 * A peek is a photograph of the library taken when the server answered; pulling a card to
 * hand moves it *now*, and the photograph is instantly wrong. That matters most for
 * `reorder_top`, which the engine refuses outright when the list names a card no longer in
 * the library — so a Brainstorm that put one card in hand and then pressed "put back in this
 * order" used to be rejected wholesale, losing the ordering the player had just done.
 */
const pulled = ref(new Set<number>())

const state = computed(() => table.viewer.value)
const peek = computed(() => table.store.peek)
const open = computed(() => state.value !== null)

const isPeek = computed(() => state.value?.kind === 'peek' && peek.value !== null)
const isLookTop = computed(() => isPeek.value && peek.value?.kind === 'look_top')

watch(
  peek,
  (next) => {
    ordered.value = next ? [...next.cards] : []
    pulled.value = new Set()
    filter.value = ''
  },
  { immediate: true },
)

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

function move(index: number, delta: number) {
  const next = [...ordered.value]
  const target = index + delta
  const card = next[index]
  const swap = next[target]
  if (!card || !swap) return
  next[index] = swap
  next[target] = card
  ordered.value = next
}

function putBack() {
  // Nothing to send while the table can't act — and keep the look open rather than throw it away.
  if (!table.canAct.value) return
  // Only the cards still on top: `ordered` has already dropped whatever was pulled out, and
  // an empty list is nothing to say at all.
  const ids = ordered.value.map((card) => card.id)
  if (ids.length > 0) table.send({ type: 'reorder_top', cards: ids })
  table.closeViewer()
}

function bottomRandom() {
  if (!table.canAct.value) return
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

function pull(
  card: PlayCardView,
  zone: PlayZone,
  placement: PlayPlacement | null = null,
  faceDown = false,
) {
  // No position onto the battlefield: the server files it into the row for its type — a
  // face-down card into the creature row, so its row can't give it away.
  table.moveLibraryCard(card.id, zone, { placement, faceDown: faceDown ? true : null })
  // It has left the library (or the top of it): drop it from both this dialog's lists, so
  // what is on screen is what a `reorder_top` may still name.
  ordered.value = ordered.value.filter((entry) => entry.id !== card.id)
  pulled.value = new Set(pulled.value).add(card.id)
}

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
  const placement = table.askFromTop()
  if (placement === null || typeof placement !== 'object') return
  const position = placement.from_top
  if (isLookTop.value && position <= ordered.value.length) {
    const rest = ordered.value.filter((entry) => entry.id !== card.id)
    rest.splice(position - 1, 0, card)
    ordered.value = rest
    return
  }
  pull(card, 'library', placement)
}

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
        </template>
      </DialogDescription>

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
            <PlayCardMenu v-if="ownPublicZone" :card="card" :zone="viewerZone">
              <PlayCard :card="card" :game="table.store.game" size="small" />
            </PlayCardMenu>
            <PlayCard v-else :card="card" :game="table.store.game" size="small" />

            <!-- My own pile: the two moves worth a button, so touch never needs the menu. -->
            <div v-if="ownPublicZone" class="flex justify-center gap-1">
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
                Hand
              </Button>
            </div>

            <template v-if="libraryMoves">
              <div v-if="isLookTop" class="flex justify-center gap-1">
                <Button
                  variant="outline"
                  size="icon-sm"
                  :disabled="index === 0"
                  :aria-label="`Move ${cardName(card)} up`"
                  @click="move(index, -1)"
                >
                  <ChevronUp class="size-4" />
                </Button>
                <Button
                  variant="outline"
                  size="icon-sm"
                  :disabled="index === cards.length - 1"
                  :aria-label="`Move ${cardName(card)} down`"
                  @click="move(index, 1)"
                >
                  <ChevronDown class="size-4" />
                </Button>
              </div>
              <div class="flex flex-wrap justify-center gap-1">
                <Button variant="ghost" size="sm" class="px-1.5" @click="pull(card, 'hand')">
                  Hand
                </Button>
                <Button variant="ghost" size="sm" class="px-1.5" @click="pull(card, 'battlefield')">
                  Play
                </Button>
                <Button
                  variant="ghost"
                  size="sm"
                  class="px-1.5"
                  @click="pull(card, 'graveyard', 'top')"
                >
                  Bin
                </Button>
                <Button
                  variant="ghost"
                  size="sm"
                  class="px-1.5"
                  @click="pull(card, 'library', 'bottom')"
                >
                  Bottom
                </Button>
                <DropdownMenu>
                  <DropdownMenuTrigger as-child>
                    <Button
                      variant="ghost"
                      size="icon-sm"
                      :aria-label="`More for ${cardName(card)}`"
                    >
                      <MoreHorizontal class="size-4" />
                    </Button>
                  </DropdownMenuTrigger>
                  <DropdownMenuContent align="end">
                    <DropdownMenuItem @select="pull(card, 'exile', 'top')">Exile</DropdownMenuItem>
                    <DropdownMenuItem @select="pull(card, 'battlefield', null, true)">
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

      <div class="mt-4 flex flex-wrap items-center justify-end gap-2">
        <p v-if="isPeek && !isLookTop" class="text-warning mr-auto text-xs">
          Remember to shuffle when you're done.
        </p>
        <Button v-if="isPeek && !isLookTop" variant="outline" @click="table.shuffle()">
          Shuffle
        </Button>
        <Button
          v-if="isLookTop"
          variant="outline"
          :disabled="!table.canAct.value"
          @click="bottomRandom"
        >
          Bottom in random order
        </Button>
        <Button v-if="isLookTop" :disabled="!table.canAct.value" @click="putBack">
          Put back in this order
        </Button>
        <Button variant="outline" @click="table.closeViewer()">Done</Button>
      </div>
    </DialogContent>
  </Dialog>
</template>
