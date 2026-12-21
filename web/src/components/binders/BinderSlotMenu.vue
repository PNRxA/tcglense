<script setup lang="ts">
import {
  ArrowRightLeft,
  ChevronsRight,
  Eraser,
  Eye,
  ListX,
  Plus,
  SquareDashed,
  SquarePlus,
  SquareSplitHorizontal,
  Trash2,
} from '@lucide/vue'
import {
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
} from '@/components/ui/dropdown-menu'

// The owner's actions menu of a pocket (`BinderSlotCell`'s dropdown content). A filled pocket:
// view, move (pick it up), remove. A reserved gap: place its card, put another card here,
// re-reserve it, view the card it waits for, clear it. On a page slot (never a cover pocket —
// the cover isn't part of the page order) both also offer the rearranging shortcuts: shift it
// and everything after it, add an empty pocket before it, and empty it closing the pocket up.
defineProps<{
  kind: 'card' | 'gap'
  /** The menu's heading — the card's name. */
  title: string
  /** A card to view (a filled pocket whose card is gone from the catalog has none). */
  canView: boolean
  /** Offer the page-order shortcuts (a page slot, not a cover pocket). */
  arrangeable: boolean
}>()
const emit = defineEmits<{
  view: []
  pickUp: []
  remove: []
  fill: []
  add: []
  reserve: []
  clear: []
  shiftFrom: []
  insertPocket: []
  closeUp: []
}>()
</script>

<template>
  <DropdownMenuContent align="center" class="w-60">
    <DropdownMenuLabel class="truncate">{{ title }}</DropdownMenuLabel>
    <DropdownMenuSeparator />
    <template v-if="kind === 'gap'">
      <DropdownMenuItem @click="emit('fill')">
        <SquarePlus class="size-4" /> Place this card
      </DropdownMenuItem>
      <DropdownMenuItem @click="emit('add')">
        <Plus class="size-4" /> Put another card here
      </DropdownMenuItem>
      <DropdownMenuItem @click="emit('reserve')">
        <SquareDashed class="size-4" /> Reserve for another card
      </DropdownMenuItem>
      <DropdownMenuItem v-if="canView" @click="emit('view')">
        <Eye class="size-4" /> View card
      </DropdownMenuItem>
    </template>
    <template v-else>
      <DropdownMenuItem v-if="canView" @click="emit('view')">
        <Eye class="size-4" /> View card
      </DropdownMenuItem>
      <DropdownMenuItem @click="emit('pickUp')">
        <ArrowRightLeft class="size-4" /> Move…
      </DropdownMenuItem>
    </template>
    <template v-if="arrangeable">
      <DropdownMenuSeparator />
      <DropdownMenuItem @click="emit('shiftFrom')">
        <ChevronsRight class="size-4" /> Shift from here…
      </DropdownMenuItem>
      <DropdownMenuItem @click="emit('insertPocket')">
        <SquareSplitHorizontal class="size-4" /> Add an empty pocket here
      </DropdownMenuItem>
    </template>
    <DropdownMenuSeparator />
    <template v-if="kind === 'gap'">
      <DropdownMenuItem @click="emit('clear')">
        <Eraser class="size-4" /> Clear gap
      </DropdownMenuItem>
      <DropdownMenuItem v-if="arrangeable" @click="emit('closeUp')">
        <ListX class="size-4" /> Clear and close up
      </DropdownMenuItem>
    </template>
    <template v-else>
      <DropdownMenuItem variant="destructive" @click="emit('remove')">
        <Trash2 class="size-4" /> Remove from binder
      </DropdownMenuItem>
      <DropdownMenuItem v-if="arrangeable" variant="destructive" @click="emit('closeUp')">
        <ListX class="size-4" /> Remove and close up
      </DropdownMenuItem>
    </template>
  </DropdownMenuContent>
</template>
