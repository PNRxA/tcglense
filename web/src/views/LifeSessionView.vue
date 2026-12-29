<script setup lang="ts">
import { computed, defineAsyncComponent, onBeforeUnmount, onMounted, ref, toRef } from 'vue'
import {
  Maximize2,
  Minimize2,
  MoreVertical,
  Repeat2,
  Sigma,
  Trash2,
  Undo2,
  UserPlus,
  WandSparkles,
} from '@lucide/vue'
import { useRouter } from 'vue-router'
import { Button } from '@/components/ui/button'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import LoadingRow from '@/components/cards/LoadingRow.vue'
import PageBreadcrumbs from '@/components/PageBreadcrumbs.vue'
import FinishGameDialog from '@/components/life/FinishGameDialog.vue'
import LeagueMatchLink from '@/components/leagues/LeagueMatchLink.vue'
import GameCountersDialog from '@/components/life/GameCountersDialog.vue'
import LifeHistoryPanel from '@/components/life/LifeHistoryPanel.vue'
import LifeMat from '@/components/life/LifeMat.vue'
import LifeSignInPrompt from '@/components/life/LifeSignInPrompt.vue'
import SeatCountersDialog from '@/components/life/SeatCountersDialog.vue'
import SeatSettingsDialog from '@/components/life/SeatSettingsDialog.vue'
import SessionScoreboard from '@/components/life/SessionScoreboard.vue'
import WakeLockPill from '@/components/life/WakeLockPill.vue'
import { useGameName } from '@/composables/useCatalog'
import {
  useAddLifePlayerMutation,
  useDeleteLifeSessionMutation,
  useRemoveLifePlayerMutation,
  useReorderLifePlayersMutation,
  useStartLifeSessionMutation,
  useUpdateLifePlayerMutation,
  useUpdateLifeSessionMutation,
} from '@/composables/useLifeCounter'
import { useLifeSession } from '@/composables/useLifeSession'
import { countersFor, type LifeCounterKind } from '@/lib/lifeCounters'
import { usePrintAssistantEntry } from '@/composables/usePrintAssistantEntry'
import { durationLabel } from '@/lib/lifeSeries'
import { lifePath, lifeSessionPath } from '@/lib/tools'
import { usePageMeta } from '@/lib/seo'
import type { LifeRotation } from '@/lib/api/life'

// The live counter: the table between the players.
//
// The mat gets the whole viewport below a slim toolbar, because during a game everything else is
// noise — the history sits below it (scroll for it) rather than beside it, and focus mode drops
// even the toolbar's page chrome. The reactive engine is `useLifeSession`; this view is the
// chrome around it plus the four structural mutations (add/edit/remove a seat, rematch) that
// aren't part of the tap loop.
const props = defineProps<{ game: string; sessionId: string }>()
const game = toRef(props, 'game')
const sessionId = computed(() => Number(props.sessionId))

const PrintAssistantDialog = defineAsyncComponent(
  () => import('@/components/printers/PrintAssistantDialog.vue'),
)

const router = useRouter()
const gameName = useGameName(game)

const life = useLifeSession(game, sessionId)
const {
  query,
  session,
  seats,
  events,
  isActive,
  signedOut,
  unavailable,
  lines,
  seatViews,
  grid,
  lastEvent,
  focused,
  elapsed,
  wakeLock,
  taps,
  shownCounters,
  countersByPlayer,
} = life

onMounted(life.startTicker)
onBeforeUnmount(life.stopTicker)

const addPlayer = useAddLifePlayerMutation()
const updatePlayer = useUpdateLifePlayerMutation()
const removePlayer = useRemoveLifePlayerMutation()
const reorderPlayers = useReorderLifePlayersMutation()
const deleteSession = useDeleteLifeSessionMutation()
const rematch = useStartLifeSessionMutation()
const updateSession = useUpdateLifeSessionMutation()

const finishOpen = ref(false)
const countersOpen = ref(false)
const settingsFor = ref<number | null>(null)
const settingsSeat = computed(
  () => seats.value.find((seat) => seat.id === settingsFor.value) ?? null,
)

/** Which seat's counter sheet is open, if any. Separate from `settingsFor`: one is "who is this
 * player", the other is "what are they carrying", and both are reachable from the same tile. */
const counterSheetFor = ref<number | null>(null)
const counterSeat = computed(
  () => seats.value.find((seat) => seat.id === counterSheetFor.value) ?? null,
)
const counterSeatState = computed(() =>
  countersFor(countersByPlayer.value, counterSheetFor.value ?? -1),
)

async function saveGameCounters(next: LifeCounterKind[]) {
  countersOpen.value = false
  await updateSession.mutateAsync({
    game: game.value,
    sessionId: sessionId.value,
    body: { counters: next },
  })
}

// Tokens for the table, from the decks at it — while a printer is paired and the server has the
// assistant.
const printAssistant = usePrintAssistantEntry()
const { open: printOpen, available: canAskForPrint } = printAssistant

const winnerId = computed(() => seats.value.find((seat) => seat.result === 'win')?.id ?? null)

const title = computed(
  () => session.value?.name || `${seats.value.length}-player ${session.value?.format ?? 'game'}`,
)

const crumbs = computed(() => [
  { label: 'Life counter', to: lifePath(game.value) },
  { label: title.value },
])

usePageMeta({
  title: () => `${title.value} — ${gameName.value} life counter`,
  canonicalPath: () => lifeSessionPath(game.value, sessionId.value),
  noindex: true,
})

async function saveSeat(value: {
  name: string
  deck_id: number | null
  commander_card_id: string | null
  rotation: LifeRotation
  life?: number
}) {
  if (settingsFor.value === null) return
  const playerId = settingsFor.value
  const { life: corrected, ...body } = value
  await updatePlayer.mutateAsync({
    game: game.value,
    sessionId: sessionId.value,
    playerId,
    body,
  })
  // Ordered, not concurrent: both writes return the whole seat row, so overlapping them lets the
  // one that answers last echo a field the other had already changed.
  if (corrected !== undefined) await life.setLife(playerId, corrected)
}

async function dropSeat() {
  if (settingsFor.value === null) return
  await removePlayer.mutateAsync({
    game: game.value,
    sessionId: sessionId.value,
    playerId: settingsFor.value,
  })
}

/**
 * Shift one seat a place earlier or later in the layout's seat order — the other half of
 * "where does everyone sit" (Facing turns a tile; this swaps which spot of the layout it holds).
 * Sent as the whole permutation, which is what the endpoint requires.
 */
async function moveSeat(direction: -1 | 1) {
  const from = seats.value.findIndex((seat) => seat.id === settingsFor.value)
  const to = from + direction
  if (from < 0 || to < 0 || to >= seats.value.length) return
  const ids = seats.value.map((seat) => seat.id)
  const moved = ids[from]
  const displaced = ids[to]
  if (moved === undefined || displaced === undefined) return
  ids[from] = displaced
  ids[to] = moved
  await reorderPlayers.mutateAsync({
    game: game.value,
    sessionId: sessionId.value,
    playerIds: ids,
  })
}

async function seatAnother() {
  await addPlayer.mutateAsync({ game: game.value, sessionId: sessionId.value, body: {} })
}

/** Same table, fresh totals — the server copies the seats and their decks. */
async function playAgain() {
  const detail = await rematch.mutateAsync({
    game: game.value,
    body: { from_session_id: sessionId.value },
  })
  await router.push(lifeSessionPath(game.value, detail.session.id))
}

async function abandon() {
  await deleteSession.mutateAsync({ game: game.value, sessionId: sessionId.value })
  await router.push(lifePath(game.value))
}

async function undoLast() {
  if (lastEvent.value) await life.undoEvent(lastEvent.value.id)
}

const finishedDuration = computed(() =>
  session.value?.finished_at ? durationLabel(elapsed.value) : null,
)
</script>

<template>
  <LifeSignInPrompt v-if="signedOut" :game-name="gameName" />

  <div v-else-if="query.isPending.value" class="mx-auto max-w-page px-4 pt-6 pb-10">
    <LoadingRow label="Loading game…" />
  </div>

  <div v-else-if="unavailable" class="mx-auto max-w-page px-4 pt-6 pb-10">
    <p class="text-destructive">
      {{
        query.error.value?.status === 404 ? "That game doesn't exist." : "Couldn't load the game."
      }}
    </p>
    <Button class="mt-4" variant="outline" @click="router.push(lifePath(game))">
      Back to the life counter
    </Button>
  </div>

  <div
    v-else-if="session"
    :class="
      focused
        ? 'bg-background fixed inset-0 z-50 flex flex-col'
        : 'mx-auto flex max-w-page flex-col px-4 pt-6 pb-10'
    "
  >
    <PageBreadcrumbs v-if="!focused" :items="crumbs" />

    <!-- Toolbar: the game's identity and the handful of actions that aren't tapping. -->
    <div
      class="flex items-center gap-2"
      :class="focused ? 'px-2 py-1.5 md:px-3 md:py-2' : 'flex-wrap pb-3'"
    >
      <h1 class="min-w-0 truncate text-lg font-semibold">{{ title }}</h1>
      <span class="text-muted-foreground shrink-0 text-sm tabular-nums">
        {{ finishedDuration ?? durationLabel(elapsed) }}
      </span>
      <WakeLockPill
        v-if="isActive"
        :class="focused ? 'max-md:hidden' : ''"
        :supported="wakeLock.supported"
        :active="wakeLock.active.value"
      />
      <span
        v-if="!isActive"
        class="bg-muted text-muted-foreground shrink-0 rounded-full px-2 py-0.5 text-xs font-medium"
      >
        Finished
      </span>

      <div class="ml-auto flex shrink-0 items-center gap-1 md:gap-2">
        <Button
          v-if="isActive"
          variant="ghost"
          size="icon-sm"
          class="max-md:size-11"
          :disabled="!lastEvent || life.isUndoing.value"
          aria-label="Undo the last life change"
          title="Undo the last life change"
          @click="undoLast"
        >
          <Undo2 class="size-4" />
        </Button>
        <!-- On the narrowest phones the toolbar has no room for it; it is in the menu instead. -->
        <Button
          v-if="isActive && canAskForPrint"
          variant="ghost"
          size="icon-sm"
          class="max-md:size-11 max-[400px]:hidden"
          aria-label="Ask for a print"
          title="Ask for a print — a token, a card, the Monarch"
          @click="printAssistant.show"
        >
          <WandSparkles class="size-4" />
        </Button>
        <Button
          v-if="isActive"
          variant="ghost"
          size="icon-sm"
          class="max-md:size-11"
          :aria-label="focused ? 'Exit focus mode' : 'Focus mode'"
          :title="focused ? 'Exit focus mode' : 'Focus mode — the table fills the screen'"
          @click="focused = !focused"
        >
          <Minimize2 v-if="focused" class="size-4" />
          <Maximize2 v-else class="size-4" />
        </Button>
        <Button v-if="isActive" size="sm" @click="finishOpen = true">Finish game</Button>
        <Button
          v-else
          size="sm"
          variant="outline"
          :disabled="rematch.isPending.value"
          @click="playAgain"
        >
          <Repeat2 class="size-4" /> Play again
        </Button>
        <DropdownMenu>
          <DropdownMenuTrigger as-child>
            <Button variant="ghost" size="icon-sm" class="max-md:size-11" aria-label="Game options">
              <MoreVertical class="size-4" />
            </Button>
          </DropdownMenuTrigger>
          <DropdownMenuContent align="end">
            <DropdownMenuItem v-if="isActive" @select="seatAnother">
              <UserPlus class="size-4" /> Add a player
            </DropdownMenuItem>
            <DropdownMenuItem v-if="isActive" @select="countersOpen = true">
              <Sigma class="size-4" /> Counters
            </DropdownMenuItem>
            <DropdownMenuItem
              v-if="isActive && canAskForPrint"
              class="min-[401px]:hidden"
              @select="printAssistant.show"
            >
              <WandSparkles class="size-4" /> Ask for a print
            </DropdownMenuItem>
            <DropdownMenuItem v-if="!isActive" @select="playAgain">
              <Repeat2 class="size-4" /> Play again
            </DropdownMenuItem>
            <DropdownMenuItem class="text-destructive" @select="abandon">
              <Trash2 class="size-4" /> Delete this game
            </DropdownMenuItem>
          </DropdownMenuContent>
        </DropdownMenu>
      </div>
    </div>

    <!-- A league match links back to its league (the server fills `league` on every detail). -->
    <div v-if="query.data.value?.league && !focused" class="-mt-1 pb-3">
      <LeagueMatchLink :league="query.data.value.league" :game="game" />
    </div>

    <p v-if="taps.error.value" class="text-destructive pb-2 text-sm" role="alert">
      Couldn't save that change ({{ taps.error.value.message }}) — the total shown is the last one
      saved.
    </p>

    <!-- The table. Sized to the viewport so the whole pod is visible without scrolling; the
         history lives below it. -->
    <div
      v-if="isActive"
      class="min-h-0"
      :class="
        focused
          ? 'flex-1 px-2 pb-2 md:px-3 md:pb-3'
          : 'h-[min(calc(75dvh-var(--app-bottom-offset)),44rem)]'
      "
    >
      <LifeMat
        :seats="seatViews"
        :grid="grid"
        :editable="true"
        :winner-id="winnerId"
        :counters="shownCounters"
        :game-slug="game"
        @bump="life.bump"
        @settings="(id) => (settingsFor = id)"
        @counters="(id) => (counterSheetFor = id)"
      />
    </div>

    <!-- Under the mat while the game runs; beside the scoreboard once it's over. -->
    <div
      v-if="!focused"
      class="grid gap-6"
      :class="isActive ? 'pt-6' : 'xl:grid-cols-[minmax(0,26rem)_minmax(0,1fr)] xl:items-start'"
    >
      <SessionScoreboard v-if="!isActive" :seats="seats" :lines="lines" :game="game" />
      <LifeHistoryPanel
        class="min-w-0"
        :lines="lines"
        :events="events"
        :seats="seats"
        :started-at="session.started_at"
        :undoable="isActive"
        :busy="life.isUndoing.value"
        @undo="life.undoEvent"
      />
    </div>

    <FinishGameDialog
      v-model:open="finishOpen"
      :seats="seats"
      :seat-views="seatViews"
      :busy="life.isFinishing.value"
      @finish="
        (winner) => {
          finishOpen = false
          life.finishGame(winner)
        }
      "
    />

    <PrintAssistantDialog
      v-if="printAssistant.opened.value"
      v-model:open="printOpen"
      :game="game"
      :life-session-id="sessionId"
    />

    <GameCountersDialog
      v-model:open="countersOpen"
      :counters="shownCounters"
      :busy="updateSession.isPending.value"
      @save="saveGameCounters"
    />

    <SeatCountersDialog
      :open="counterSheetFor !== null"
      :seat="counterSeat"
      :counters="counterSeatState"
      :seats="seats"
      :shown="shownCounters"
      :tracked="session.counters"
      :value="life.counterValue"
      :editable="isActive"
      @update:open="(open) => !open && (counterSheetFor = null)"
      @bump="life.bumpCounter"
    />

    <SeatSettingsDialog
      :open="settingsFor !== null"
      :seat="settingsSeat"
      :game="game"
      :removable="seats.length > 1"
      :seat-count="seats.length"
      :busy="
        updatePlayer.isPending.value ||
        removePlayer.isPending.value ||
        reorderPlayers.isPending.value
      "
      @update:open="(open) => !open && (settingsFor = null)"
      @save="saveSeat"
      @move="moveSeat"
      @remove="dropSeat"
    />
  </div>
</template>
