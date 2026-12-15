<script setup lang="ts">
import { computed } from 'vue'
import { Pencil, Trash2, UserMinus, UserPlus, Users } from '@lucide/vue'
import { Button } from '@/components/ui/button'
import type { LeagueDetail, LeaguePlayer } from '@/lib/api'
import { isLeagueFinished, LEAGUE_MAX_PLAYERS } from '@/lib/leagues'

// The roster: who's in, what they play by default, and who has dropped. Removing someone who has
// sat at any table is refused by the server (their results are part of everyone else's
// standings), so that 409 comes back as `removeRefusedFor` and the row offers "Drop" instead.
const props = defineProps<{
  detail: LeagueDetail
  busy?: boolean
  /** The member whose removal was just refused because they've played — offer a drop. */
  removeRefusedFor?: number | null
}>()

const emit = defineEmits<{
  add: []
  edit: [player: LeaguePlayer]
  drop: [player: LeaguePlayer, dropped: boolean]
  remove: [player: LeaguePlayer]
}>()

const locked = computed(() => isLeagueFinished(props.detail.league))
const full = computed(() => props.detail.players.length >= LEAGUE_MAX_PLAYERS)

function link(player: LeaguePlayer): string | null {
  return player.deck_name ?? player.commander_name
}
</script>

<template>
  <div class="space-y-3">
    <div v-if="!detail.players.length" class="rounded-xl border border-dashed p-6 text-center">
      <Users class="text-muted-foreground mx-auto size-6" aria-hidden="true" />
      <p class="mt-2 font-medium">No players yet</p>
      <p class="text-muted-foreground mx-auto mt-1 max-w-sm text-sm">
        Add everyone in the league, then pair the first round.
      </p>
    </div>

    <ul v-else class="divide-y rounded-xl border">
      <li v-for="player in detail.players" :key="player.id" class="p-3">
        <div class="flex items-center gap-2">
          <div class="min-w-0 flex-1">
            <p class="flex items-center gap-2 text-sm font-medium">
              <span class="truncate" :class="player.dropped ? 'text-muted-foreground' : ''">
                {{ player.name }}
              </span>
              <span
                v-if="player.dropped"
                class="bg-muted text-muted-foreground shrink-0 rounded-full px-2 py-0.5 text-xs font-normal"
              >
                Dropped
              </span>
            </p>
            <p class="text-muted-foreground truncate text-xs">
              {{ link(player) ?? 'No default deck' }}
            </p>
          </div>
          <div class="flex shrink-0 items-center gap-1">
            <Button
              variant="ghost"
              size="icon-sm"
              :disabled="locked || busy"
              :aria-label="`Edit ${player.name}`"
              @click="emit('edit', player)"
            >
              <Pencil class="size-4" />
            </Button>
            <Button
              variant="ghost"
              size="sm"
              :disabled="locked || busy"
              :aria-label="`${player.dropped ? 'Reinstate' : 'Drop'} ${player.name}`"
              @click="emit('drop', player, !player.dropped)"
            >
              <UserMinus v-if="!player.dropped" class="size-4" />
              <UserPlus v-else class="size-4" />
              <span class="hidden sm:inline">{{ player.dropped ? 'Reinstate' : 'Drop' }}</span>
            </Button>
            <Button
              variant="ghost"
              size="icon-sm"
              :disabled="locked || busy"
              :aria-label="`Remove ${player.name}`"
              @click="emit('remove', player)"
            >
              <Trash2 class="size-4" />
            </Button>
          </div>
        </div>
        <div
          v-if="removeRefusedFor === player.id"
          class="bg-warning/15 border-warning/40 mt-2 flex flex-wrap items-center gap-2 rounded-lg border p-2 text-xs"
          role="alert"
        >
          <span class="text-warning min-w-0 flex-1">
            {{ player.name }} has sat at a table, so their results stay in the standings. Drop them
            to stop pairing them instead.
          </span>
          <Button
            v-if="!player.dropped"
            size="sm"
            variant="outline"
            :disabled="busy"
            @click="emit('drop', player, true)"
          >
            Drop {{ player.name }}
          </Button>
        </div>
      </li>
    </ul>

    <Button variant="outline" size="sm" :disabled="locked || busy || full" @click="emit('add')">
      <UserPlus class="size-4" /> Add a player
    </Button>
    <p v-if="full" class="text-muted-foreground text-xs">
      A league holds at most {{ LEAGUE_MAX_PLAYERS }} players.
    </p>
  </div>
</template>
