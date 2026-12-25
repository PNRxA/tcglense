import { computed, ref, watch, watchEffect, type Ref } from 'vue'
import { useQueryClient } from '@tanstack/vue-query'
import type { LifeCounter, LifeEvent, LifeSeat } from '@/lib/api'
import type { LifeRotation } from '@/lib/api/life'
import {
  COMMANDER_DAMAGE,
  countersFor,
  indexCounters,
  lethalReason,
  visibleCounters,
  type LifeCounterKind,
  type SeatCounters,
} from '@/lib/lifeCounters'
import { matPlacement, resolveLayout, type SeatPlacement } from '@/lib/lifeLayout'
import { lifeLines, type LifeLine } from '@/lib/lifeSeries'
import {
  useAdjustLifeMutation,
  useFinishLifeSessionMutation,
  useLifeSessionQuery,
  useUndoLifeEventMutation,
} from '@/composables/useLifeCounter'
import { useFullViewport } from '@/composables/useFullViewport'
import { useLifeTaps } from '@/composables/useLifeTaps'
import { useLifeDevicesEnabled } from '@/composables/usePublicConfig'
import { liveRefreshInterval } from '@/lib/lifeLiveRefresh'
import { useWakeLock } from '@/composables/useWakeLock'
import { useAuthStore } from '@/stores/auth'

/** A screen that gets laid on the table: a phone or tablet by its size, or by touch being its
 * main input (a large tablet in landscape is as wide as a laptop). */
function isTableDevice(): boolean {
  return window.matchMedia?.('(width < 80rem), (pointer: coarse)')?.matches === true
}

/**
 * The live life-counter engine: everything `LifeSessionView` needs to render and drive one
 * tracked game, so the view stays a template.
 *
 * It layers four things that are each tested (or testable) on their own:
 *
 * - the session read (`useLifeCounter`),
 * - the tap batching (`useLifeTaps`) — the display total is the server's plus whatever is still
 *   pending, so a tap shows instantly and the history still records one change per run of taps,
 * - the placement maths (`lib/lifeLayout`) — seats resolved to grid cells and rotations,
 * - the screen wake lock (`useWakeLock`), held only while a game is actually in progress: a
 *   finished scoreboard has no claim on your battery.
 */

/**
 * What a run of taps accumulates against: one seat's life, or one of its counters — and, for
 * commander damage, one particular opponent's commander.
 *
 * This is the client's name for the server's replay chain (`replay_seat` folds one chain per
 * `(counter, source)`), which is why batching keys by it: a 7-point commander hit becomes one
 * history row rather than seven, and it can commit alongside the life tap that follows without
 * either being applied against the other's value.
 */
export interface TapTarget {
  playerId: number
  /** Absent = the seat's life total. */
  counter?: LifeCounterKind
  /** Only ever set for `commander_damage`. */
  sourcePlayerId?: number
}

/** The chain a target belongs to, as a stable key for the tap engine. */
export function tapKey(target: TapTarget): string {
  return `${target.playerId}:${target.counter ?? 'life'}:${target.sourcePlayerId ?? ''}`
}

/** One seat, ready to render: the server's row plus where it sits and what to show right now. */
export interface LifeSeatView {
  seat: LifeSeat
  placement: SeatPlacement
  /** The total to display: committed life plus any uncommitted taps. */
  life: number
  /** Uncommitted delta, for the "−3" chip that shows before the commit lands. */
  pending: number
  /** That seat's life over time, for its sparkline. */
  line: LifeLine | undefined
  /** The seat's counters as the server derived them — never re-folded here. */
  counters: SeatCounters
  /**
   * Why this seat is out, if it is ("21 commander damage") — a **suggestion** shown on the
   * tile and offered when finishing, never something that finishes the game itself.
   */
  lethal: string | null
}

export function useLifeSession(game: Ref<string>, sessionId: Ref<number>) {
  const queryClient = useQueryClient()
  const devicesEnabled = useLifeDevicesEnabled()
  // Declared before the taps it reads (assigned below), so the query can take it up front.
  const liveInterval = ref<number | false>(false)
  const query = useLifeSessionQuery(game, sessionId, undefined, liveInterval)
  const detail = computed(() => query.data.value)
  const session = computed(() => detail.value?.session)
  const seats = computed<LifeSeat[]>(() => session.value?.players ?? [])
  const events = computed<LifeEvent[]>(() => detail.value?.events ?? [])
  const isActive = computed(() => session.value?.status === 'active')

  const auth = useAuthStore()
  /** Nobody is signed in, so the page is the sign-in prompt whatever the cache still holds. */
  const signedOut = computed(() => auth.sessionResolved && !auth.isAuthenticated)
  /**
   * There is no game to show: it never loaded, or it has since been deleted elsewhere (404). Any
   * other failed background read keeps the running game on the table — the copy we hold is still
   * the game being played.
   */
  const unavailable = computed(
    () => query.isError.value && (!session.value || query.error.value?.status === 404),
  )

  // The counter state, exactly as the server folded it — indexed for lookup, never re-derived.
  const counterRows = computed<LifeCounter[]>(() => detail.value?.counters ?? [])
  const countersByPlayer = computed(() => indexCounters(counterRows.value))
  /** Which counter rows the mat shows: the ones tracked, plus any that hold a value anyway. */
  const shownCounters = computed<LifeCounterKind[]>(() =>
    visibleCounters(session.value?.counters ?? [], counterRows.value),
  )

  const adjust = useAdjustLifeMutation()
  const finish = useFinishLifeSessionMutation()
  const undo = useUndoLifeEventMutation()

  /**
   * Live-game writes in flight. Every write on the open game — a tap commit, a correction, an
   * undo, a finish — goes through {@link guarded}: the background refresh stays off while any
   * runs, and a read already in flight is cancelled first, so a read answered before the write
   * can never land after its response and resurrect the old state (`lib/lifeLiveRefresh.ts`).
   */
  const writing = ref(0)
  async function guarded<T>(write: () => Promise<T>): Promise<T> {
    writing.value++
    try {
      await queryClient.cancelQueries({
        queryKey: ['life-session', game.value, sessionId.value],
      })
      return await write()
    } finally {
      writing.value--
    }
  }

  const taps = useLifeTaps<TapTarget>({
    key: tapKey,
    commit: (target, delta) =>
      guarded(() =>
        adjust.mutateAsync({
          game: game.value,
          sessionId: sessionId.value,
          playerId: target.playerId,
          change: {
            delta,
            ...(target.counter ? { counter: target.counter } : {}),
            ...(target.sourcePlayerId !== undefined
              ? { source_player_id: target.sourcePlayerId }
              : {}),
          },
        }),
      ),
  })

  // A paired life-counter device can change this game, so the open game re-reads itself —
  // only while nothing of ours is pending or committing (`lib/lifeLiveRefresh.ts`).
  watchEffect(() => {
    liveInterval.value = liveRefreshInterval({
      devicesEnabled: devicesEnabled.value,
      active: isActive.value,
      pending: taps.hasPending.value,
      committing: taps.isCommitting.value || writing.value > 0,
    })
  })

  // Only hold the screen awake for a game being played — and only once it has actually loaded,
  // so a failed read doesn't leave the lock held on an error page.
  const wakeLock = useWakeLock(() => isActive.value && seats.value.length > 0)

  const layout = computed(() => resolveLayout(session.value?.layout ?? '', seats.value.length))

  const lines = computed(() =>
    session.value ? lifeLines(seats.value, events.value, session.value.started_at) : [],
  )

  const seatViews = computed<LifeSeatView[]>(() => {
    const placement = matPlacement(
      layout.value,
      seats.value.length,
      seats.value.map((seat) => seat.rotation as LifeRotation),
    )
    const byPlayer = new Map(lines.value.map((line) => [line.playerId, line]))
    return seats.value.map((seat, index) => {
      const pending = taps.pendingFor({ playerId: seat.id })
      const counters = countersFor(countersByPlayer.value, seat.id)
      return {
        seat,
        placement: placement.seats[index] ?? { column: 'span 1', row: 'span 1', rotation: 0 },
        life: seat.life + pending,
        pending,
        line: byPlayer.get(seat.id),
        counters,
        // Read against the *displayed* life, so a seat tapped to zero reads as out before the
        // commit lands — the same immediacy the total itself has.
        lethal: lethalReason({ ...seat, life: seat.life + pending }, counters),
      }
    })
  })

  const grid = computed(() => {
    const placement = matPlacement(layout.value, seats.value.length)
    return { gridTemplateColumns: placement.columns, gridTemplateRows: placement.rows }
  })

  /** A tap on a seat's + / − zone. Ignored on a finished game — the mat is read-only then. */
  function bump(playerId: number, delta: number) {
    if (!isActive.value) return
    taps.bump({ playerId }, delta)
  }

  /**
   * A tap on one of a seat's counters. Batched exactly like a life tap: a commander hit for 7 is
   * seven taps of the same button, and it should read back as one 7-point hit.
   */
  function bumpCounter(target: TapTarget, delta: number) {
    if (!isActive.value) return
    taps.bump(target, delta)
  }

  /** The uncommitted delta for a counter chain, for the same "+3 in flight" chip life gets. */
  function pendingCounter(target: TapTarget): number {
    return taps.pendingFor(target)
  }

  /**
   * The value to show for a counter: what the server folded, plus anything still uncommitted.
   */
  function counterValue(target: TapTarget): number {
    const seat = countersFor(countersByPlayer.value, target.playerId)
    const committed =
      target.counter === COMMANDER_DAMAGE
        ? (seat.commanderDamage.get(target.sourcePlayerId ?? -1) ?? 0)
        : target.counter
          ? (seat.values[target.counter] ?? 0)
          : 0
    return committed + taps.pendingFor(target)
  }

  /**
   * Correct a seat's total outright. Any pending taps for that seat are discarded first —
   * they described a change *to* a number the user is now replacing, so committing them after
   * the correction would move it again.
   */
  async function setLife(playerId: number, life: number) {
    if (!isActive.value) return
    const target: TapTarget = { playerId }
    taps.discard(target)
    // A delta already sent for this seat is applied relative to the server's total, so letting it
    // land after the absolute correction would move the number the user just set.
    await taps.commit(target)
    await guarded(() =>
      adjust.mutateAsync({
        game: game.value,
        sessionId: sessionId.value,
        playerId,
        change: { life },
      }),
    )
  }

  /**
   * Record the result. Pending taps are flushed *and awaited* first: finishing makes the session
   * immutable, so a life write still in flight would come back 409 and the last hit of the game
   * would be lost from the totals the result is read against.
   */
  async function finishGame(winnerPlayerId: number | null) {
    await taps.flush()
    await guarded(() =>
      finish.mutateAsync({ game: game.value, sessionId: sessionId.value, winnerPlayerId }),
    )
  }

  async function undoEvent(eventId: number) {
    await guarded(() => undo.mutateAsync({ game: game.value, sessionId: sessionId.value, eventId }))
  }

  /** The newest recorded change, which is the one an "Undo" button should offer. */
  const lastEvent = computed<LifeEvent | undefined>(() => events.value[events.value.length - 1])

  /**
   * Focus mode: the mat fills the viewport and the site's chrome gets out of the way. A game being
   * played on a phone or tablet opens in it — the screen is lying between the players, where a
   * sidebar or a tab bar only takes room from the totals. Recording the result ends it, because
   * what comes next (the scoreboard, the history, the way out) is on the page.
   */
  const focused = ref(false)
  watch(
    [sessionId, isActive],
    ([, active]) => {
      focused.value = active && (focused.value || isTableDevice())
    },
    { immediate: true },
  )
  // Only while the mat is what's on screen: the sign-in prompt and the error page are ordinary
  // pages, and need the site's navigation.
  useFullViewport(computed(() => focused.value && !signedOut.value && !unavailable.value))

  /** Elapsed play time, ticking while the game is live so the toolbar can show it. */
  const now = ref(Date.now())
  let ticker: ReturnType<typeof setInterval> | undefined
  const elapsed = computed(() => {
    const start = session.value ? Date.parse(session.value.started_at) : NaN
    if (Number.isNaN(start)) return 0
    const end = session.value?.finished_at ? Date.parse(session.value.finished_at) : now.value
    return Math.max(0, (Number.isNaN(end) ? now.value : end) - start)
  })
  function startTicker() {
    // 20s is fine for a minute-resolution label and costs nothing.
    ticker ??= setInterval(() => {
      now.value = Date.now()
    }, 20_000)
  }
  function stopTicker() {
    if (ticker !== undefined) {
      clearInterval(ticker)
      ticker = undefined
    }
  }

  return {
    query,
    detail,
    session,
    seats,
    events,
    isActive,
    signedOut,
    unavailable,
    layout,
    lines,
    seatViews,
    grid,
    lastEvent,
    focused,
    elapsed,
    startTicker,
    stopTicker,
    wakeLock,
    taps,
    shownCounters,
    countersByPlayer,
    bump,
    bumpCounter,
    pendingCounter,
    counterValue,
    setLife,
    finishGame,
    undoEvent,
    isFinishing: computed(() => finish.isPending.value),
    isUndoing: computed(() => undo.isPending.value),
  }
}
