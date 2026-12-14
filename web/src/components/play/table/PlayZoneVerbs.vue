<script setup lang="ts">
import { computed, ref } from 'vue'
import { Layers } from '@lucide/vue'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogTitle } from '@/components/ui/dialog'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { usePlayTableContext } from '@/composables/usePlayTable'
import { zoneVerbsFor, type PlayZoneVerb } from '@/lib/playBatch'

// "All of this zone" verbs — Wrath of God, Bojuka Bog, Wheel of Fortune, Elixir of Immortality —
// as one menu beside the zone they empty.
//
// Every one confirms first: each moves a whole zone at once, none can be undone by moving back
// (the order is gone, a token stops existing, a shuffle is a shuffle), and the button sits on
// the table where a stray press is cheap to make. The confirm names the count so "discard 1"
// and "discard 11" don't read the same. The words and the frames live in `lib/playBatch`; this
// renders them and asks.
const props = withDefaults(
  defineProps<{
    source: PlayZoneVerb['source']
    /** The trigger's text; without one the trigger is an icon button. */
    label?: string | null
    side?: 'top' | 'bottom'
  }>(),
  { label: null, side: 'bottom' },
)

const table = usePlayTableContext()

const verbs = computed(() =>
  zoneVerbsFor(props.source).map((verb) => ({
    ...verb,
    count: table.selection.zoneVerbCount(verb.id),
  })),
)
const empty = computed(() => verbs.value.every((verb) => verb.count === 0))

const SOURCE_NAMES: Record<PlayZoneVerb['source'], string> = {
  graveyard: 'graveyard',
  hand: 'hand',
  battlefield: 'battlefield',
}

const pending = ref<(PlayZoneVerb & { count: number }) | null>(null)

const pendingText = computed(() =>
  pending.value ? pending.value.confirm.replace('{n}', String(pending.value.count)) : '',
)

function ask(verb: PlayZoneVerb & { count: number }) {
  pending.value = verb
}

function confirm() {
  const verb = pending.value
  pending.value = null
  if (verb) table.selection.runZoneVerb(verb.id)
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
    <DropdownMenuContent align="end" :side="side">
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

  <Dialog :open="pending !== null" @update:open="(value: boolean) => !value && (pending = null)">
    <DialogContent
      class="bg-background w-[min(92vw,24rem)] rounded-xl border p-6 shadow-xl"
      data-play-dialog="zone-verb"
    >
      <DialogTitle>{{ pending?.label }}?</DialogTitle>
      <DialogDescription>{{ pendingText }} There's no undo.</DialogDescription>
      <div class="mt-5 flex justify-end gap-2">
        <Button variant="outline" @click="pending = null">Cancel</Button>
        <Button variant="destructive" data-play-confirm="zone-verb" @click="confirm">
          {{ pending?.label }}
        </Button>
      </div>
    </DialogContent>
  </Dialog>
</template>
