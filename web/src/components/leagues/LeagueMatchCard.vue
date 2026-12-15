<script setup lang="ts">
import { computed } from 'vue'
import { Crown, ExternalLink, Play, Trash2 } from '@lucide/vue'
import { RouterLink } from 'vue-router'
import { Button, buttonVariants } from '@/components/ui/button'
import MatchStateChip from '@/components/leagues/MatchStateChip.vue'
import type { LeagueMatch } from '@/lib/api'
import { matchDrawn, matchHasGame, matchWinner } from '@/lib/leagues'
import { lifeSessionPath } from '@/lib/tools'

// One table of a round: who sits there, its state, and the one thing to do next — start its
// game, or open it. The result is the life counter's (the match only links to the game), so a
// finished table highlights the winner the game recorded.
const props = defineProps<{
  match: LeagueMatch
  game: string
  /** A finished league freezes match writes. */
  locked?: boolean
  busy?: boolean
}>()

const emit = defineEmits<{ start: []; delete: [] }>()

const winner = computed(() => matchWinner(props.match))
const drawn = computed(() => matchDrawn(props.match))
const hasGame = computed(() => matchHasGame(props.match))
const label = computed(() =>
  props.match.state === 'bye' ? 'Bye' : `Table ${props.match.table_number}`,
)
</script>

<template>
  <article
    class="bg-card flex flex-col gap-3 rounded-xl border p-3"
    :aria-label="`Round ${match.round}, ${label}`"
  >
    <header class="flex items-center gap-2">
      <h4 class="shrink-0 text-sm font-medium whitespace-nowrap">{{ label }}</h4>
      <MatchStateChip :state="match.state" />
      <Button
        variant="ghost"
        size="icon-sm"
        class="ml-auto"
        :disabled="locked || busy"
        :aria-label="`Delete ${label.toLowerCase()} from round ${match.round}`"
        :title="locked ? 'This league is finished' : 'Delete this table'"
        @click="emit('delete')"
      >
        <Trash2 class="size-4" />
      </Button>
    </header>

    <ul class="space-y-1 text-sm">
      <li
        v-for="seat in match.players"
        :key="seat.league_player_id"
        class="flex items-center gap-2"
        :class="
          winner && seat.league_player_id === winner.league_player_id
            ? 'text-success font-semibold'
            : match.state === 'finished' && !drawn
              ? 'text-muted-foreground'
              : ''
        "
      >
        <Crown
          v-if="winner && seat.league_player_id === winner.league_player_id"
          class="size-3.5 shrink-0"
          aria-label="Winner"
        />
        <span class="min-w-0 flex-1 truncate">{{ seat.name }}</span>
        <span
          v-if="match.state === 'active' && seat.life !== null"
          class="text-muted-foreground shrink-0 text-xs tabular-nums"
        >
          {{ seat.life }} life
        </span>
        <span v-else-if="seat.result === 'draw'" class="text-muted-foreground shrink-0 text-xs">
          Draw
        </span>
      </li>
    </ul>

    <div v-if="match.state !== 'bye'" class="mt-auto flex">
      <Button
        v-if="match.state === 'pending'"
        size="sm"
        class="w-full"
        :disabled="locked || busy"
        @click="emit('start')"
      >
        <Play class="size-4" /> Start game
      </Button>
      <RouterLink
        v-else-if="hasGame && match.session_id !== null"
        :to="lifeSessionPath(game, match.session_id)"
        :class="buttonVariants({ variant: 'outline', size: 'sm' })"
        class="w-full"
      >
        <ExternalLink class="size-4" aria-hidden="true" />
        {{ match.state === 'active' ? 'Open game' : 'View game' }}
      </RouterLink>
    </div>
  </article>
</template>
