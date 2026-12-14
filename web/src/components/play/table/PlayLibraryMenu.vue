<script setup lang="ts">
import {
  DropdownMenuCheckboxItem,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
} from '@/components/ui/dropdown-menu'
import PlayHandRandomItems from '@/components/play/table/PlayHandRandomItems.vue'
import { usePlayTableContext } from '@/composables/usePlayTable'

// What my library pile's dropdown offers — one list, rendered by both rails (the desktop
// column and the phone's row of tiles), so the two can never drift apart.
//
// Flat runs under small headings rather than sub-menus: a sub-menu is a hover gesture, and on a
// phone the menu opens upward from a tile under the thumb, where a fly-out has nowhere to go.
// The list scrolls when the viewport is short (the content is capped at the available height).
//
// The middle runs are the point of this menu: everything a card can ask of a library **without
// anyone looking at it** — mill, exile from the top (face up, or the top card face down, which
// nobody — me included — may then look at), manifest/cloak, the bottom card — and revealing the
// top in place. None of them peeks; the server moves the cards unseen.
//
// The standing reveal (Future Sight, Courser of Kruphix) is one checkable entry whose check is
// the server's flag (`keeps_top_revealed` on my seat), never what this tab last sent — so it is
// right after a reload or from a second tab — and picking it asks for the opposite.
//
// "Stop revealing" ends a one-shot `reveal_top`, so it is offered only while one can be
// showing (`canStopRevealing`): not for the standing rule's lone card, which only the checkbox
// turns off.
//
// The last run is the hand-wide "… at random" verbs (`PlayHandRandomItems`): the server picks
// which cards, the player only how many.
//
// Every verb goes flat (`canAct`) for a spectator, a seat that conceded and a finished game —
// the socket would refuse them all — but "View revealed cards" stays: looking is for everyone.
withDefaults(defineProps<{ side?: 'top' | 'bottom' }>(), { side: 'bottom' })

const table = usePlayTableContext()
</script>

<template>
  <DropdownMenuContent align="start" :side="side" class="w-60">
    <DropdownMenuItem :disabled="!table.canAct.value" @select="table.draw(1)"
      >Draw a card</DropdownMenuItem
    >
    <DropdownMenuItem :disabled="!table.canAct.value" @select="table.draw(7)"
      >Draw seven</DropdownMenuItem
    >
    <DropdownMenuItem :disabled="!table.canAct.value" @select="table.drawFromBottom()"
      >Draw from the bottom</DropdownMenuItem
    >
    <DropdownMenuSeparator />
    <DropdownMenuItem :disabled="!table.canAct.value" @select="table.lookTop()"
      >Look at the top…</DropdownMenuItem
    >
    <DropdownMenuItem :disabled="!table.canAct.value" @select="table.searchLibrary()"
      >Search library…</DropdownMenuItem
    >
    <DropdownMenuSeparator />
    <DropdownMenuLabel class="text-muted-foreground text-xs font-normal">
      Without looking
    </DropdownMenuLabel>
    <DropdownMenuItem :disabled="!table.canAct.value" @select="table.mill()"
      >Mill…</DropdownMenuItem
    >
    <DropdownMenuItem :disabled="!table.canAct.value" @select="table.exileTop()"
      >Exile from the top…</DropdownMenuItem
    >
    <DropdownMenuItem :disabled="!table.canAct.value" @select="table.exileTopFaceDown()"
      >Exile top card face down</DropdownMenuItem
    >
    <DropdownMenuItem :disabled="!table.canAct.value" @select="table.playTopFaceDown()"
      >Play top card face down</DropdownMenuItem
    >
    <DropdownMenuItem :disabled="!table.canAct.value" @select="table.bottomToGraveyard()">
      Bottom card to graveyard
    </DropdownMenuItem>
    <DropdownMenuSeparator />
    <DropdownMenuLabel class="text-muted-foreground text-xs font-normal">Reveal</DropdownMenuLabel>
    <DropdownMenuItem
      v-if="table.myLibraryTop.value.length > 0 && table.store.mySeatId !== null"
      @select="table.openRevealedTop(table.store.mySeatId)"
    >
      View revealed cards
    </DropdownMenuItem>
    <DropdownMenuItem :disabled="!table.canAct.value" @select="table.revealTop()"
      >Reveal the top…</DropdownMenuItem
    >
    <DropdownMenuItem
      v-if="table.canStopRevealing.value"
      :disabled="!table.canAct.value"
      @select="table.stopRevealing()"
    >
      Stop revealing
    </DropdownMenuItem>
    <DropdownMenuCheckboxItem
      :disabled="!table.canAct.value"
      :model-value="table.myKeepsTopRevealed.value"
      @select="table.keepTopRevealed(!table.myKeepsTopRevealed.value)"
    >
      Play with the top card revealed
    </DropdownMenuCheckboxItem>
    <DropdownMenuSeparator />
    <DropdownMenuItem :disabled="!table.canAct.value" @select="table.shuffle()"
      >Shuffle</DropdownMenuItem
    >
    <DropdownMenuItem :disabled="!table.canAct.value" @select="table.mulligan()"
      >Mulligan…</DropdownMenuItem
    >
    <!-- The hand-wide at-random verbs, beside Mulligan — the other thing done to a whole hand. -->
    <PlayHandRandomItems />
  </DropdownMenuContent>
</template>
