<script setup lang="ts">
import { computed } from 'vue'
import { MoreHorizontal } from '@lucide/vue'
import { Button } from '@/components/ui/button'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { usePlayTableContext } from '@/composables/usePlayTable'
import { zoneLabel } from '@/lib/playTable'
import type { PlayBatchActionId } from '@/lib/playBatch'

// The bar a multi-selection shows: how many cards, the verbs that act on all of them, and the
// way out.
//
// It is the touch route above all — a long press's "Select" puts the table in select mode,
// taps then toggle cards, and this bar is where the verbs are — but it shows for a mouse
// selection too, because a selection nobody can see the size of is how six lands become five.
// Like the hand's action bar it is an overlay, so showing it never re-flows the table.
//
// `inline` renders it in the zone viewer's footer instead: the viewer is a modal dialog, and a
// bar floating over the table behind it could be seen but not pressed.
withDefaults(defineProps<{ inline?: boolean }>(), { inline: false })

const table = usePlayTableContext()
const selection = table.selection

const count = computed(() => selection.cards.value.length)

/** The verbs worth a button of their own, in the order they are looked for. */
const QUICK: PlayBatchActionId[] = ['tap', 'untap', 'play', 'to_hand', 'to_graveyard', 'to_exile']
const quick = computed(() => {
  const byId = new Map(selection.actions.value.map((action) => [action.id, action]))
  return QUICK.flatMap((id) => byId.get(id) ?? []).slice(0, 3)
})

const QUICK_LABELS: Partial<Record<PlayBatchActionId, string>> = {
  to_hand: 'Hand',
  to_graveyard: 'Graveyard',
  to_exile: 'Exile',
}

const summary = computed(() => {
  const zone = selection.zone.value
  if (!zone) return 'Tap cards to select them'
  return `${count.value} selected · ${zoneLabel(zone)}`
})
</script>

<template>
  <div
    v-if="selection.showBar.value"
    class="bg-popover text-popover-foreground pointer-events-auto flex items-center gap-1 rounded-lg border p-1 shadow-lg"
    :class="
      inline
        ? 'w-full'
        : 'absolute bottom-full left-1/2 z-30 mb-1 w-[min(32rem,calc(100%-0.5rem))] -translate-x-1/2'
    "
    role="toolbar"
    aria-label="Selected cards"
    data-play-selection-bar
  >
    <span class="text-muted-foreground min-w-0 flex-1 truncate px-1 text-xs" aria-live="polite">
      {{ summary }}
    </span>
    <Button
      v-for="action in quick"
      :key="action.id"
      size="sm"
      :variant="action.destructive ? 'destructive' : 'outline'"
      class="px-2"
      :disabled="!table.canAct.value"
      @click="selection.run(action.id)"
    >
      {{ QUICK_LABELS[action.id] ?? action.label }}
    </Button>
    <DropdownMenu v-if="selection.actions.value.length > 0">
      <DropdownMenuTrigger as-child>
        <Button variant="outline" size="icon-sm" aria-label="More actions for the selected cards">
          <MoreHorizontal class="size-4" />
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end" side="top">
        <DropdownMenuItem
          v-for="action in selection.actions.value"
          :key="action.id"
          :variant="action.destructive ? 'destructive' : 'default'"
          @select="selection.run(action.id)"
        >
          {{ action.label }}
        </DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
    <Button
      variant="ghost"
      size="sm"
      class="px-2"
      aria-label="Done selecting"
      @click="selection.clear()"
    >
      Done
    </Button>
  </div>
</template>
