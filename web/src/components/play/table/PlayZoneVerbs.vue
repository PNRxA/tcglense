<script setup lang="ts">
import { Layers } from '@lucide/vue'
import { Button } from '@/components/ui/button'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import PlayZoneVerbConfirm from '@/components/play/table/PlayZoneVerbConfirm.vue'
import { usePlayTableContext } from '@/composables/usePlayTable'
import { usePlayZoneVerbs } from '@/composables/usePlayZoneVerbs'
import type { PlayZoneVerb } from '@/lib/playBatch'

// A zone's own "all of this zone" menu, beside the zone it empties — the battlefield's corner
// and the graveyard viewer's footer. (The hand's run lives in the hand menu, `PlayHandMenu`.)
// The asking is `usePlayZoneVerbs`; this renders the trigger and the list.
const props = withDefaults(
  defineProps<{
    source: PlayZoneVerb['source']
    /** The trigger's text; without one the trigger is an icon button. */
    label?: string | null
  }>(),
  { label: null },
)

const table = usePlayTableContext()
const engine = usePlayZoneVerbs(table.selection, () => props.source)
const { verbs, empty, ask, confirm } = engine

const SOURCE_NAMES: Record<PlayZoneVerb['source'], string> = {
  graveyard: 'graveyard',
  hand: 'hand',
  battlefield: 'battlefield',
}

defineExpose({ verbs, ask, confirm })
</script>

<template>
  <DropdownMenu>
    <DropdownMenuTrigger as-child>
      <Button
        v-if="label"
        variant="outline"
        size="sm"
        :disabled="!table.canAct.value || empty"
        :data-play-zone-verbs="source"
      >
        {{ label }}
      </Button>
      <Button
        v-else
        variant="outline"
        size="icon-sm"
        class="bg-background/80"
        :disabled="!table.canAct.value || empty"
        :aria-label="`Whole ${SOURCE_NAMES[source]} actions`"
        :data-play-zone-verbs="source"
      >
        <Layers class="size-4" />
      </Button>
    </DropdownMenuTrigger>
    <DropdownMenuContent align="end">
      <DropdownMenuItem
        v-for="verb in verbs"
        :key="verb.id"
        :disabled="verb.count === 0"
        :data-play-zone-verb="verb.id"
        @select="ask(verb)"
      >
        {{ verb.label }}
      </DropdownMenuItem>
    </DropdownMenuContent>
  </DropdownMenu>

  <PlayZoneVerbConfirm :engine="engine" />
</template>
