<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { Button, buttonVariants } from '@/components/ui/button'
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from '@/components/ui/dialog'
import { Label } from '@/components/ui/label'
import LoadingRow from '@/components/cards/LoadingRow.vue'
import LeagueRoundSelect from '@/components/leagues/LeagueRoundSelect.vue'
import { useLifeSessionsQuery } from '@/composables/useLifeCounter'
import type { LeagueDetail, LifeSession } from '@/lib/api'
import type { AttachLeagueMatchBody } from '@/lib/api/leagues'
import { LIFE_SESSIONS_MAX_LIMIT } from '@/lib/api/life'
import { attachedSessionIds, defaultRound } from '@/lib/leagues'

// File a game you already tracked on the life counter as a league table — active or finished.
// The server matches each seat to a roster member by name (case-insensitively) and adds a name it
// doesn't know as a new member, so the copy says so before the user picks. Games already in this
// league are left out; one in another league is the server's 409, shown as its message. The list
// is the server's largest page of newest games; when it comes back full there may be older ones,
// so the copy never claims to have shown every game.
const props = defineProps<{
  detail: LeagueDetail
  game: string
  busy?: boolean
  error?: string | null
}>()
const emit = defineEmits<{ attach: [body: AttachLeagueMatchBody] }>()

const open = defineModel<boolean>('open', { required: true })

const { data, isPending, isError } = useLifeSessionsQuery(
  computed(() => props.game),
  undefined,
  open,
  LIFE_SESSIONS_MAX_LIMIT,
)

/** A full page: older games may exist beyond it. */
const truncated = computed(() => (data.value?.data.length ?? 0) >= LIFE_SESSIONS_MAX_LIMIT)

const taken = computed(() => attachedSessionIds(props.detail))
/** Games that can become a table: not already here, and with a table to speak of. */
const sessions = computed(() =>
  (data.value?.data ?? []).filter(
    (session) => !taken.value.has(session.id) && session.players.length >= 2,
  ),
)

const sessionId = ref<number | null>(null)
const round = ref(1)

watch(open, (isOpen) => {
  if (!isOpen) return
  sessionId.value = null
  round.value = defaultRound(props.detail)
})

function title(session: LifeSession): string {
  return session.name || `${session.players.length}-player ${session.format ?? 'game'}`
}

function when(session: LifeSession): string {
  return new Date(session.started_at).toLocaleString(undefined, {
    dateStyle: 'medium',
    timeStyle: 'short',
  })
}

function submit() {
  if (sessionId.value === null) return
  emit('attach', { session_id: sessionId.value, round: round.value })
}
</script>

<template>
  <Dialog v-model:open="open">
    <DialogContent
      anchor="top"
      class="bg-background max-h-[85dvh] w-[min(92vw,32rem)] overflow-y-auto rounded-xl border p-6 shadow-xl"
    >
      <DialogTitle>Add an existing game</DialogTitle>
      <DialogDescription>
        Pick a game from your life counter. Each seat is matched to a player in this league by name;
        a name that isn't on the roster joins it as a new player. A finished game's result counts
        straight away.
      </DialogDescription>

      <form class="mt-4 space-y-4" @submit.prevent="submit">
        <LoadingRow v-if="isPending" label="Loading your games…" />
        <p v-else-if="isError" class="text-destructive text-sm">Couldn't load your games.</p>
        <fieldset v-else>
          <legend class="mb-2 text-sm font-medium">Game</legend>
          <div v-if="sessions.length" class="max-h-72 space-y-1 overflow-y-auto pr-1">
            <label
              v-for="session in sessions"
              :key="session.id"
              class="hover:bg-accent/40 has-[:checked]:border-ring flex cursor-pointer items-start gap-3 rounded-lg border p-3 text-sm"
            >
              <input
                v-model="sessionId"
                type="radio"
                name="league-attach-session"
                :value="session.id"
                class="mt-1"
              />
              <span class="min-w-0 flex-1">
                <span class="flex items-center gap-2 font-medium">
                  <span class="truncate">{{ title(session) }}</span>
                  <span
                    v-if="session.status === 'active'"
                    class="bg-warning/15 text-warning shrink-0 rounded-full px-2 py-0.5 text-xs"
                  >
                    In progress
                  </span>
                </span>
                <span class="text-muted-foreground block truncate">
                  {{ session.players.map((seat) => seat.name).join(', ') }}
                </span>
                <span class="text-muted-foreground block text-xs">{{ when(session) }}</span>
              </span>
            </label>
          </div>
          <p v-else-if="truncated" class="text-muted-foreground text-sm">
            No games to add among your {{ LIFE_SESSIONS_MAX_LIMIT }} most recent — each one of two
            or more players is already in this league.
          </p>
          <p v-else-if="data?.data.length" class="text-muted-foreground text-sm">
            No games to add — every game of two or more players you've tracked is already in this
            league.
          </p>
          <p v-else class="text-muted-foreground text-sm">
            You haven't tracked any games on the life counter yet.
          </p>
          <p
            v-if="sessions.length && truncated"
            class="text-muted-foreground mt-2 text-xs"
            data-testid="league-attach-truncated"
          >
            Only your {{ LIFE_SESSIONS_MAX_LIMIT }} most recent games are shown.
          </p>
        </fieldset>

        <div class="space-y-2">
          <Label for="league-attach-round">Round</Label>
          <LeagueRoundSelect id="league-attach-round" v-model="round" :detail="detail" />
        </div>

        <p v-if="error" class="text-destructive text-sm" role="alert">{{ error }}</p>

        <div class="flex justify-end gap-2">
          <DialogClose :class="buttonVariants({ variant: 'ghost' })">Cancel</DialogClose>
          <Button type="submit" :disabled="busy || sessionId === null">Add game</Button>
        </div>
      </form>
    </DialogContent>
  </Dialog>
</template>
