<script setup lang="ts">
import { computed } from 'vue'
import { Shuffle } from '@lucide/vue'
import { Button } from '@/components/ui/button'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { usePlayTableContext } from '@/composables/usePlayTable'
import { cardTypeBuckets, isPubliclyReadable } from '@/lib/playTable'
import type { PlayCardView } from '@/lib/api/play'

// "Return a creature card at random from your graveyard", "an opponent exiles a card at random
// from your exile": a pick the table needs nobody to choose. The server draws it and the whole
// table reads the result in the log and the banner. It **only announces** — nothing moves, in
// anyone's pile — so it is offered on an opponent's graveyard too; the owner then moves the
// named card the ordinary way.
const props = defineProps<{
  seatId: number
  zone: 'graveyard' | 'exile'
  cards: PlayCardView[]
}>()

const table = usePlayTableContext()

/**
 * Only cards everyone can read are candidates — never a face-down exiled card, not even one this
 * viewer may look at; the engine refuses a pick among none.
 */
const shown = computed(() => props.cards.filter(isPubliclyReadable))
const buckets = computed(() => cardTypeBuckets(props.cards))
const disabled = computed(
  () => !table.canAct.value || table.store.mySeatId === null || shown.value.length === 0,
)
</script>

<template>
  <div class="flex min-w-0 flex-wrap items-center gap-2">
    <DropdownMenu>
      <DropdownMenuTrigger as-child>
        <Button variant="outline" :disabled="disabled">
          <Shuffle class="size-4" />
          Pick at random
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="start" side="top">
        <DropdownMenuItem @select="table.randomCard(props.seatId, props.zone)">
          Any card
        </DropdownMenuItem>
        <template v-if="buckets.length > 0">
          <DropdownMenuSeparator />
          <DropdownMenuItem
            v-for="bucket in buckets"
            :key="bucket.type"
            @select="table.randomCard(props.seatId, props.zone, bucket.ids)"
          >
            {{ bucket.type }}
            <span class="text-muted-foreground ml-auto pl-3 text-xs tabular-nums">
              {{ bucket.ids.length }}
            </span>
          </DropdownMenuItem>
        </template>
      </DropdownMenuContent>
    </DropdownMenu>
    <p class="text-muted-foreground text-xs">The table is told which card; nothing moves.</p>
  </div>
</template>
