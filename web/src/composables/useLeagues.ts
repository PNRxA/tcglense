import type { Ref } from 'vue'
import { useQueryClient, type QueryClient } from '@tanstack/vue-query'
import {
  addLeaguePlayer,
  attachLeagueMatch,
  createLeague,
  createLeagueMatch,
  deleteLeague,
  deleteLeagueMatch,
  getLeague,
  getLeagues,
  pairLeagueRound,
  removeLeaguePlayer,
  startLeagueMatch,
  updateLeague,
  updateLeaguePlayer,
  type AttachLeagueMatchBody,
  type LeaguePatchBody,
  type LeaguePlayerPatchBody,
  type NewLeagueBody,
  type NewLeagueMatchBody,
  type NewLeaguePlayerBody,
  type PairRoundBody,
} from '@/lib/api/leagues'
import type { League, LeagueDetail, LeagueMatchStarted } from '@/lib/api'
import { adoptSession, invalidateLifeSessions } from '@/composables/useLifeCounter'
import { useAuthedMutation, useAuthedQuery } from '@/lib/queries'

// ---------- League query + mutation composables ----------
//
// Same idioms as `useLifeCounter.ts`: one key family per game (`['leagues', game, …]`, which
// `useAuthCacheReset` matches by its `league` head), reactive params inside the key as refs, and
// option objects as intermediate variables so TanStack's deep types survive the `useAuthed*`
// wrappers.
//
// Every write but start / delete echoes the whole `LeagueDetail`, so it is **adopted** into the
// detail cache (no refetch round trip) and the list — a different shape carrying counts — is
// invalidated.
//
// The two surfaces are coupled both ways (docs/invariants.md "Tools: leagues"):
// - a league write that creates, links or unlinks a life game (start, attach, delete a match,
//   delete the league) refreshes the life-session queries, whose `league` ref it changed;
// - a life write that changes a game's result or existence (finish, delete) refreshes this whole
//   family (`invalidateLeagues` in `useLifeCounter.ts`, which owns it so the two modules don't
//   import each other), because standings are derived from those games — so they are fresh when
//   the user comes back from a table.

export function leagueListKey(game: string) {
  return ['leagues', game, 'list'] as const
}

export function leagueDetailKey(game: string, leagueId: number) {
  return ['leagues', game, 'detail', leagueId] as const
}

// ----- Reads -----

/** The caller's leagues for a game, newest first. */
export function useLeaguesQuery(game: Ref<string>) {
  const options = {
    queryKey: ['leagues', game, 'list'],
    queryFn: (token: string) => getLeagues(token, game.value),
    staleTime: 30_000,
  }
  return useAuthedQuery<{ data: League[] }>(options)
}

/**
 * One league in full. A short `staleTime`: every write here adopts the authoritative detail, and
 * the life counter invalidates the family when a game's result changes, so a background refetch
 * only matters for edits made on another device.
 */
export function useLeagueQuery(game: Ref<string>, leagueId: Ref<number>, enabled?: Ref<boolean>) {
  const options = {
    queryKey: ['leagues', game, 'detail', leagueId],
    queryFn: (token: string) => getLeague(token, game.value, leagueId.value),
    enabled,
    staleTime: 10_000,
  }
  return useAuthedQuery<LeagueDetail>(options)
}

// ----- Cache maintenance -----

/** Adopt a write's authoritative detail, and refresh the list's counts. */
export function adoptLeague(qc: QueryClient, game: string, detail: LeagueDetail) {
  qc.setQueryData(leagueDetailKey(game, detail.league.id), detail)
  qc.invalidateQueries({ queryKey: leagueListKey(game) })
}

/**
 * A league write changed which life games are league games: refresh every cached life detail
 * (its `league` ref) and the session list. Prefix-matched, since a match delete or a league
 * delete may unlink a game the caller never cached by id.
 */
function invalidateLifeLinks(qc: QueryClient, game: string) {
  qc.invalidateQueries({ queryKey: ['life-session', game] })
  invalidateLifeSessions(qc, game)
}

// ----- Mutation variable shapes -----

export interface CreateLeagueVars {
  game: string
  body: NewLeagueBody
}
export interface LeagueVars {
  game: string
  leagueId: number
}
export interface UpdateLeagueVars extends LeagueVars {
  body: LeaguePatchBody
}
export interface AddLeaguePlayerVars extends LeagueVars {
  body: NewLeaguePlayerBody
}
export interface UpdateLeaguePlayerVars extends LeagueVars {
  playerId: number
  body: LeaguePlayerPatchBody
}
export interface LeaguePlayerVars extends LeagueVars {
  playerId: number
}
export interface PairRoundVars extends LeagueVars {
  body: PairRoundBody
}
export interface CreateLeagueMatchVars extends LeagueVars {
  body: NewLeagueMatchBody
}
export interface AttachLeagueMatchVars extends LeagueVars {
  body: AttachLeagueMatchBody
}
export interface LeagueMatchVars extends LeagueVars {
  matchId: number
}

// ----- Mutations -----

/** A write that echoes the detail and touches nothing on the life side. */
function useDetailMutation<V extends LeagueVars | CreateLeagueVars>(
  fn: (token: string, vars: V) => Promise<LeagueDetail>,
  alsoLife = false,
) {
  const qc = useQueryClient()
  const options = {
    mutationFn: fn,
    onSuccess: (detail: LeagueDetail, vars: V) => {
      adoptLeague(qc, vars.game, detail)
      if (alsoLife) invalidateLifeLinks(qc, vars.game)
    },
  }
  return useAuthedMutation<LeagueDetail, V>(options)
}

export function useCreateLeagueMutation() {
  return useDetailMutation((token, vars: CreateLeagueVars) =>
    createLeague(token, vars.game, vars.body),
  )
}

export function useUpdateLeagueMutation() {
  return useDetailMutation((token, vars: UpdateLeagueVars) =>
    updateLeague(token, vars.game, vars.leagueId, vars.body),
  )
}

export function useDeleteLeagueMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, vars: LeagueVars) => deleteLeague(token, vars.game, vars.leagueId),
    onSuccess: (_d: void, vars: LeagueVars) => {
      qc.removeQueries({ queryKey: leagueDetailKey(vars.game, vars.leagueId) })
      qc.invalidateQueries({ queryKey: leagueListKey(vars.game) })
      // Its games are kept, but their league link is gone.
      invalidateLifeLinks(qc, vars.game)
    },
  }
  return useAuthedMutation<void, LeagueVars>(options)
}

export function useAddLeaguePlayerMutation() {
  return useDetailMutation((token, vars: AddLeaguePlayerVars) =>
    addLeaguePlayer(token, vars.game, vars.leagueId, vars.body),
  )
}

export function useUpdateLeaguePlayerMutation() {
  return useDetailMutation((token, vars: UpdateLeaguePlayerVars) =>
    updateLeaguePlayer(token, vars.game, vars.leagueId, vars.playerId, vars.body),
  )
}

export function useRemoveLeaguePlayerMutation() {
  return useDetailMutation((token, vars: LeaguePlayerVars) =>
    removeLeaguePlayer(token, vars.game, vars.leagueId, vars.playerId),
  )
}

export function usePairLeagueRoundMutation() {
  return useDetailMutation((token, vars: PairRoundVars) =>
    pairLeagueRound(token, vars.game, vars.leagueId, vars.body),
  )
}

export function useCreateLeagueMatchMutation() {
  return useDetailMutation((token, vars: CreateLeagueMatchVars) =>
    createLeagueMatch(token, vars.game, vars.leagueId, vars.body),
  )
}

export function useAttachLeagueMatchMutation() {
  return useDetailMutation(
    (token, vars: AttachLeagueMatchVars) =>
      attachLeagueMatch(token, vars.game, vars.leagueId, vars.body),
    true,
  )
}

export function useDeleteLeagueMatchMutation() {
  return useDetailMutation(
    (token, vars: LeagueMatchVars) =>
      deleteLeagueMatch(token, vars.game, vars.leagueId, vars.matchId),
    true,
  )
}

/** Open a pending match's life game: both answers are adopted, ready to navigate to the game. */
export function useStartLeagueMatchMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, vars: LeagueMatchVars) =>
      startLeagueMatch(token, vars.game, vars.leagueId, vars.matchId),
    onSuccess: (started: LeagueMatchStarted, vars: LeagueMatchVars) => {
      adoptLeague(qc, vars.game, started.league)
      adoptSession(qc, vars.game, started.session)
    },
  }
  return useAuthedMutation<LeagueMatchStarted, LeagueMatchVars>(options)
}
