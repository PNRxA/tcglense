import type { Ref } from 'vue'
import { useQueryClient, type QueryClient } from '@tanstack/vue-query'
import {
  addLifePlayer,
  adjustLife,
  deleteLifeSession,
  finishLifeSession,
  getLifeDeckRecords,
  getLifePlayStats,
  getLifeSession,
  getLifeSessions,
  removeLifePlayer,
  reorderLifePlayers,
  startLifeSession,
  undoLifeEvent,
  updateLifePlayer,
  updateLifeSession,
  type LifeChangeBody,
  type LifeLayout,
  type LifeRotation,
  type LifeSessionStatus,
  type NewLifeSeat,
  type StartLifeSessionBody,
} from '@/lib/api/life'
import type {
  ApiError,
  LifeChange,
  LifeCounter,
  LifeDeckRecord,
  LifePlayStats,
  LifeSeat,
  LifeSession,
  LifeSessionDetail,
} from '@/lib/api'
import { useAuthedMutation, useAuthedQuery } from '@/lib/queries'

// ---------- Life-counter query + mutation composables ----------
//
// The life counter is a per-user *container* surface like decks — many tracked games per
// game, each with seats and a life history — so it lives beside the holdings factories
// rather than inside them, mirroring `useDecks.ts`'s idioms: every key family starts with
// `life` so `useAuthCacheReset` wipes it on an identity change, reactive params go INSIDE the
// query key as refs, and each option object is an intermediate variable with explicitly typed
// callbacks so TanStack's deeply-reactive types don't trip excess-property checks through the
// `useAuthed*` wrappers.
//
// What's different from decks: most writes return the **whole session** and are written
// straight into the cache with `setQueryData` instead of invalidating. A life counter is a
// live surface — a refetch round trip after every change would make the totals visibly lag
// the taps — and the server's response is already the complete authoritative state, so
// adopting it is both faster and no less correct. The list is invalidated separately, since
// it's a different shape.

/** The query key for one tracked game's detail — shared by the reads and the cache patches. */
export function lifeSessionKey(game: string, sessionId: number) {
  return ['life-session', game, sessionId] as const
}

// ----- Reads -----

/** The caller's tracked games for a game, newest first. `status` narrows to in-progress. */
export function useLifeSessionsQuery(
  game: Ref<string>,
  status?: Ref<LifeSessionStatus | undefined>,
  enabled?: Ref<boolean>,
  limit?: number,
) {
  const options = {
    // `limit` (absent = the server's default page) is part of the key, so a longer page never
    // answers from — or overwrites — the default one's cache entry.
    queryKey: ['life-sessions', game, status, ...(limit === undefined ? [] : [limit])],
    queryFn: (token: string) =>
      getLifeSessions(token, game.value, { status: status?.value, limit }),
    enabled,
  }
  return useAuthedQuery<{ data: LifeSession[] }>(options)
}

/**
 * One tracked game in full. `sessionId` is a ref inside the key, so navigating between games
 * refetches.
 *
 * `staleTime: 0` and no refetch-on-focus: this is the live game, and every write already
 * writes the authoritative response into the cache. The one background read is `refetchInterval`
 * (off unless given — `lib/lifeLiveRefresh.ts` turns it on only while a paired device could be
 * changing the game and no tap is pending or committing; the tap commit also cancels any read in
 * flight first), so an older read never clobbers a just-committed total. Never in a hidden tab.
 */
export function useLifeSessionQuery(
  game: Ref<string>,
  sessionId: Ref<number>,
  enabled?: Ref<boolean>,
  refetchInterval?: Ref<number | false>,
) {
  const options = {
    queryKey: ['life-session', game, sessionId],
    queryFn: (token: string) => getLifeSession(token, game.value, sessionId.value),
    enabled,
    staleTime: 0,
    refetchOnWindowFocus: false,
    refetchInterval: refetchInterval ?? (false as const),
    refetchIntervalInBackground: false,
  }
  return useAuthedQuery<LifeSessionDetail>(options)
}

/** Per-deck win/loss records across finished games. `deckId` narrows to one deck. */
export function useLifeDeckRecordsQuery(
  game: Ref<string>,
  deckId?: Ref<number | undefined>,
  enabled?: Ref<boolean>,
) {
  const options = {
    queryKey: ['life-deck-records', game, deckId],
    queryFn: (token: string) => getLifeDeckRecords(token, game.value, deckId?.value),
    enabled,
  }
  return useAuthedQuery<{ data: LifeDeckRecord[] }>(options)
}

/**
 * The caller's play stats over finished games. Only finishing or deleting a game moves them, and
 * both invalidate this key, so a minute of staleness costs nothing — and it's a whole-history
 * aggregate in the API's tighter Analytics rate class, so it shouldn't refetch on every focus.
 */
export function useLifePlayStatsQuery(game: Ref<string>, enabled?: Ref<boolean>) {
  const options = {
    queryKey: ['life-play-stats', game],
    queryFn: (token: string) => getLifePlayStats(token, game.value),
    enabled,
    staleTime: 60_000,
  }
  return useAuthedQuery<LifePlayStats>(options)
}

// ----- Cache maintenance -----

/**
 * Mark every league read for a game stale. A league's standings and per-deck records are derived
 * from its matches' life games, so a write that changes a game's result or existence (finish,
 * delete) must call this — or the league page shows the old table when the user comes back from
 * the game. The family key is `useLeagues.ts`'s (`['leagues', game, …]`); the helper lives here so
 * the two composables don't import each other.
 */
export function invalidateLeagues(qc: QueryClient, game: string) {
  qc.invalidateQueries({ queryKey: ['leagues', game] })
}

/** Adopt a write's authoritative session into the cache, and refresh the derived lists. */
export function adoptSession(qc: QueryClient, game: string, detail: LifeSessionDetail) {
  qc.setQueryData(lifeSessionKey(game, detail.session.id), detail)
  qc.invalidateQueries({ queryKey: ['life-sessions', game] })
  // A finished game changes the per-deck record, and the play stats built on the same seats.
  qc.invalidateQueries({ queryKey: ['life-deck-records', game] })
  qc.invalidateQueries({ queryKey: ['life-play-stats', game] })
}

/**
 * Fold one change into the cached session: swap in the authoritative seat, append the event,
 * and — for a change to a counter rather than to life — swap in the counter's new value.
 *
 * The hot path deliberately doesn't adopt a whole session (the commit response is just the
 * seat + its event, so the round trip stays small), which means the patch has to be idempotent
 * against a concurrent read: an event id already present is not appended twice.
 *
 * The counter is *replaced*, never accumulated: the server sends where that counter now stands,
 * so adding a delta here would be a second fold of the same history — the thing the whole
 * derived-counter design exists to avoid.
 */
export function applyLifeChange(
  qc: QueryClient,
  game: string,
  sessionId: number,
  change: LifeChange,
) {
  qc.setQueryData<LifeSessionDetail>(lifeSessionKey(game, sessionId), (current) => {
    if (!current) return current
    const moved = change.counter
    const sameChain = (row: LifeCounter) =>
      row.player_id === moved?.player_id &&
      row.counter === moved.counter &&
      row.source_player_id === moved.source_player_id
    return {
      session: {
        ...current.session,
        players: current.session.players.map((seat) => {
          if (seat.id !== change.player.id) return seat
          // A counter commit owns the seat's counters, not its `life` — the total it echoes is
          // whatever the row held inside that transaction. Since taps are batched per
          // `(seat, counter, source)` chain, one seat can have several commits in flight at
          // once, so adopting this one's stale total would revert a life tap that landed first.
          // Same reasoning as `useUpdateLifePlayerMutation` below.
          return change.counter ? { ...change.player, life: seat.life } : change.player
        }),
      },
      events: current.events.some((event) => event.id === change.event.id)
        ? current.events
        : [...current.events, change.event],
      counters: !moved
        ? current.counters
        : current.counters.some(sameChain)
          ? current.counters.map((row) => (sameChain(row) ? moved : row))
          : [...current.counters, moved],
    }
  })
}

/** Refresh the session list (and, after a delete, drop the detached detail entry). */
export function invalidateLifeSessions(qc: QueryClient, game: string) {
  qc.invalidateQueries({ queryKey: ['life-sessions', game] })
}

// ----- Mutation variable shapes -----

export interface StartSessionVars {
  game: string
  body: StartLifeSessionBody
}
export interface SessionVars {
  game: string
  sessionId: number
}
export interface UpdateSessionVars extends SessionVars {
  body: { name?: string; format?: string; layout?: LifeLayout; counters?: string[] }
}
export interface FinishSessionVars extends SessionVars {
  winnerPlayerId: number | null
}
export interface AddPlayerVars extends SessionVars {
  body: NewLifeSeat
}
export interface UpdatePlayerVars extends SessionVars {
  playerId: number
  body: {
    name: string
    deck_id?: number | null
    commander_card_id?: string | null
    rotation?: LifeRotation
  }
}
export interface PlayerVars extends SessionVars {
  playerId: number
}
export interface ReorderPlayersVars extends SessionVars {
  playerIds: number[]
}
export interface AdjustLifeVars extends SessionVars {
  playerId: number
  change: LifeChangeBody
}
export interface UndoEventVars extends SessionVars {
  eventId: number
}

// ----- Mutations -----

export function useStartLifeSessionMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, vars: StartSessionVars) =>
      startLifeSession(token, vars.game, vars.body),
    onSuccess: (detail: LifeSessionDetail, vars: StartSessionVars) =>
      adoptSession(qc, vars.game, detail),
  }
  return useAuthedMutation<LifeSessionDetail, StartSessionVars>(options)
}

export function useUpdateLifeSessionMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, vars: UpdateSessionVars) =>
      updateLifeSession(token, vars.game, vars.sessionId, vars.body),
    // The header write returns the session without its history, so patch the header in place
    // rather than adopting (which would drop the events).
    onSuccess: (session: LifeSession, vars: UpdateSessionVars) => {
      qc.setQueryData<LifeSessionDetail>(lifeSessionKey(vars.game, vars.sessionId), (current) =>
        current ? { ...current, session } : current,
      )
      invalidateLifeSessions(qc, vars.game)
    },
  }
  return useAuthedMutation<LifeSession, UpdateSessionVars>(options)
}

export function useFinishLifeSessionMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, vars: FinishSessionVars) =>
      finishLifeSession(token, vars.game, vars.sessionId, vars.winnerPlayerId),
    onSuccess: (detail: LifeSessionDetail, vars: FinishSessionVars) => {
      adoptSession(qc, vars.game, detail)
      // A recorded result moves the standings of the league this game is a match of.
      if (detail.league) invalidateLeagues(qc, vars.game)
    },
  }
  return useAuthedMutation<LifeSessionDetail, FinishSessionVars>(options)
}

export function useDeleteLifeSessionMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, vars: SessionVars) =>
      deleteLifeSession(token, vars.game, vars.sessionId),
    onSuccess: (_d: void, vars: SessionVars) => {
      qc.removeQueries({ queryKey: lifeSessionKey(vars.game, vars.sessionId) })
      invalidateLifeSessions(qc, vars.game)
      qc.invalidateQueries({ queryKey: ['life-deck-records', vars.game] })
      qc.invalidateQueries({ queryKey: ['life-play-stats', vars.game] })
      // A deleted league game returns its match to pending and takes its result out of the
      // standings. The detail is gone, so whether it was one is unknown — refresh them all.
      invalidateLeagues(qc, vars.game)
    },
  }
  return useAuthedMutation<void, SessionVars>(options)
}

export function useAddLifePlayerMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, vars: AddPlayerVars) =>
      addLifePlayer(token, vars.game, vars.sessionId, vars.body),
    onSuccess: (detail: LifeSessionDetail, vars: AddPlayerVars) =>
      adoptSession(qc, vars.game, detail),
  }
  return useAuthedMutation<LifeSessionDetail, AddPlayerVars>(options)
}

export function useUpdateLifePlayerMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, vars: UpdatePlayerVars) =>
      updateLifePlayer(token, vars.game, vars.sessionId, vars.playerId, vars.body),
    onSuccess: (seat: LifeSeat, vars: UpdatePlayerVars) => {
      qc.setQueryData<LifeSessionDetail>(lifeSessionKey(vars.game, vars.sessionId), (current) =>
        current
          ? {
              ...current,
              session: {
                ...current.session,
                // This endpoint owns the seat's metadata, not its `life` — the total it echoes is
                // whatever the row held when it was read. Keeping the cached life means a life
                // write that resolves in the other order can't be reverted on screen by a rename.
                players: current.session.players.map((p) =>
                  p.id === seat.id ? { ...seat, life: p.life } : p,
                ),
              },
            }
          : current,
      )
      invalidateLifeSessions(qc, vars.game)
    },
  }
  return useAuthedMutation<LifeSeat, UpdatePlayerVars>(options)
}

export function useRemoveLifePlayerMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, vars: PlayerVars) =>
      removeLifePlayer(token, vars.game, vars.sessionId, vars.playerId),
    onSuccess: (detail: LifeSessionDetail, vars: PlayerVars) => adoptSession(qc, vars.game, detail),
  }
  return useAuthedMutation<LifeSessionDetail, PlayerVars>(options)
}

export function useReorderLifePlayersMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, vars: ReorderPlayersVars) =>
      reorderLifePlayers(token, vars.game, vars.sessionId, vars.playerIds),
    onSuccess: (detail: LifeSessionDetail, vars: ReorderPlayersVars) =>
      adoptSession(qc, vars.game, detail),
  }
  return useAuthedMutation<LifeSessionDetail, ReorderPlayersVars>(options)
}

/**
 * Commit one life change. Called by the tap engine (`useLifeSession`) after it has batched a
 * run of taps into a single delta, so this is one request per *committed* change, not per tap.
 */
export function useAdjustLifeMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, vars: AdjustLifeVars) =>
      adjustLife(token, vars.game, vars.sessionId, vars.playerId, vars.change),
    onSuccess: (change: LifeChange, vars: AdjustLifeVars) =>
      applyLifeChange(qc, vars.game, vars.sessionId, change),
  }
  return useAuthedMutation<LifeChange, AdjustLifeVars>(options)
}

export function useUndoLifeEventMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, vars: UndoEventVars) =>
      undoLifeEvent(token, vars.game, vars.sessionId, vars.eventId),
    onSuccess: (detail: LifeSessionDetail, vars: UndoEventVars) =>
      adoptSession(qc, vars.game, detail),
  }
  return useAuthedMutation<LifeSessionDetail, UndoEventVars>(options)
}

/** Re-exported so views can name the error type without reaching into the client. */
export type { ApiError }
