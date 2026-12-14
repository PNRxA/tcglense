<script setup lang="ts">
import { computed } from 'vue'
import {
  ContextMenu,
  ContextMenuContent,
  ContextMenuItem,
  ContextMenuLabel,
  ContextMenuSeparator,
  ContextMenuTrigger,
} from '@/components/ui/context-menu'
import { usePlayTableContext } from '@/composables/usePlayTable'
import { PLAY_MENU_GROUPS, cardName, menuActionKey, type PlayMenuAction } from '@/lib/playTable'
import type { PlayBatchAction } from '@/lib/playBatch'
import type { PlayCardView, PlayZone } from '@/lib/api/play'

// The verbs of one card, on right-click / long-press / the Menu key.
//
// The list itself is computed by `menuActionsFor` in `lib/playTable` rather than by `v-if`s
// here, because "what may this card do" is a six-zone × mine/theirs × format matrix — as
// markup it would be unreadable and untestable, and the first thing to rot would be the
// entries that only appear for someone else's permanent. This component's whole job is to
// render the descriptors in group order and hand the chosen id back to the engine.
//
// Two additions for multi-select (`usePlaySelection`): on a card that is part of an active
// selection the menu is the **selection's** (`batchActionsFor` — "Tap", "To graveyard" … for
// all of them, one frame each), and on any card I may select it ends with "Select", which is
// touch's way into select mode: a long press already means "this card's menu", so selecting
// is one entry in it rather than a second meaning for the same press.
const props = defineProps<{ card: PlayCardView; zone: PlayZone }>()

const table = usePlayTableContext()
const selection = table.selection

const actions = computed(() => table.menuFor(props.card, props.zone))

/** True while this card's menu speaks for the whole selection. */
const batch = computed(() => selection.active.value && selection.has(props.card.id))

/** One rendered entry, single-card or the selection's: its key, words and what it does. */
interface MenuEntry {
  key: string
  label: string
  destructive?: boolean
  run: () => void
}

/** The entries, bucketed into the runs a separator goes between. */
const groups = computed<{ group: string; items: MenuEntry[] }[]>(() => {
  if (batch.value) {
    return (['state', 'counters', 'move'] as const)
      .map((group) => ({
        group,
        items: selection.actions.value
          .filter((action: PlayBatchAction) => action.group === group)
          .map((action) => ({
            key: action.id,
            label: action.label,
            destructive: action.destructive,
            run: () => selection.run(action.id),
          })),
      }))
      .filter((bucket) => bucket.items.length > 0)
  }
  return PLAY_MENU_GROUPS.map((group) => ({
    group,
    items: actions.value
      .filter((action: PlayMenuAction) => action.group === group)
      .map((action) => ({
        key: menuActionKey(action),
        label: action.label,
        destructive: action.destructive,
        run: () => table.runMenuAction(action.id, props.card, action),
      })),
  })).filter((bucket) => bucket.items.length > 0)
})

/** Offer "Select" on a card that may join a selection and isn't in one already. */
const offerSelect = computed(
  () => !batch.value && selection.canSelect(props.card) && !selection.has(props.card.id),
)

const disabled = computed(() => actions.value.length === 0 && !batch.value)

const heading = computed(() =>
  batch.value ? `${selection.cards.value.length} cards selected` : cardName(props.card),
)
</script>

<template>
  <ContextMenu>
    <ContextMenuTrigger :disabled="disabled">
      <slot />
    </ContextMenuTrigger>
    <ContextMenuContent v-if="!disabled" class="w-52">
      <ContextMenuLabel>{{ heading }}</ContextMenuLabel>
      <template v-for="(bucket, index) in groups" :key="bucket.group">
        <ContextMenuSeparator v-if="index > 0" />
        <ContextMenuItem
          v-for="action in bucket.items"
          :key="action.key"
          :variant="action.destructive ? 'destructive' : 'default'"
          @select="action.run()"
        >
          {{ action.label }}
        </ContextMenuItem>
      </template>
      <template v-if="offerSelect">
        <ContextMenuSeparator />
        <ContextMenuItem data-play-menu-select @select="selection.startSelecting(card)">
          Select…
        </ContextMenuItem>
      </template>
    </ContextMenuContent>
  </ContextMenu>
</template>
