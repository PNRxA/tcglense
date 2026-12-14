<script setup lang="ts">
import {
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
} from '@/components/ui/dropdown-menu'
import { usePlayTableContext } from '@/composables/usePlayTable'

// What my library pile's dropdown offers — one list, rendered by both rails (the desktop
// column and the phone's row of tiles), so the two can never drift apart.
//
// Flat runs under small headings rather than sub-menus: a sub-menu is a hover gesture, and on a
// phone the menu opens upward from a tile under the thumb, where a fly-out has nowhere to go.
// The list scrolls when the viewport is short (the content is capped at the available height).
//
// The middle runs are the point of this menu: everything a card can ask of a library **without
// anyone looking at it** — mill, exile from the top, manifest/cloak, the bottom card — and
// revealing the top in place. None of them peeks; the server moves the cards unseen.
//
// The standing reveal (Future Sight, Courser of Kruphix) is two plain entries rather than one
// checkbox: the server never tells a seat whether its flag is on (`library_top` looks the same
// for a one-shot reveal), and a checkmark guessed from what this tab last sent would be wrong
// after a reload or a second tab. Asking for the state it's already in is refused, and the
// refusal surfaces through the table's ordinary error path.
withDefaults(defineProps<{ side?: 'top' | 'bottom' }>(), { side: 'bottom' })

const table = usePlayTableContext()
</script>

<template>
  <DropdownMenuContent align="start" :side="side" class="w-60">
    <DropdownMenuItem @select="table.draw(1)">Draw a card</DropdownMenuItem>
    <DropdownMenuItem @select="table.draw(7)">Draw seven</DropdownMenuItem>
    <DropdownMenuItem @select="table.drawFromBottom()">Draw from the bottom</DropdownMenuItem>
    <DropdownMenuSeparator />
    <DropdownMenuItem @select="table.lookTop()">Look at the top…</DropdownMenuItem>
    <DropdownMenuItem @select="table.searchLibrary()">Search library…</DropdownMenuItem>
    <DropdownMenuSeparator />
    <DropdownMenuLabel class="text-muted-foreground text-xs font-normal">
      Without looking
    </DropdownMenuLabel>
    <DropdownMenuItem @select="table.mill()">Mill…</DropdownMenuItem>
    <DropdownMenuItem @select="table.exileTop()">Exile from the top…</DropdownMenuItem>
    <DropdownMenuItem @select="table.playTopFaceDown()">Play top card face down</DropdownMenuItem>
    <DropdownMenuItem @select="table.bottomToGraveyard()">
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
    <DropdownMenuItem @select="table.revealTop()">Reveal the top…</DropdownMenuItem>
    <DropdownMenuItem v-if="table.myLibraryTop.value.length > 0" @select="table.stopRevealing()">
      Stop revealing
    </DropdownMenuItem>
    <DropdownMenuItem @select="table.keepTopRevealed(true)">
      Play with the top card revealed
    </DropdownMenuItem>
    <DropdownMenuItem @select="table.keepTopRevealed(false)">
      Stop playing with the top card revealed
    </DropdownMenuItem>
    <DropdownMenuSeparator />
    <DropdownMenuItem @select="table.shuffle()">Shuffle</DropdownMenuItem>
    <DropdownMenuItem @select="table.mulligan()">Mulligan…</DropdownMenuItem>
  </DropdownMenuContent>
</template>
