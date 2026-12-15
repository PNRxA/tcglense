import { request } from './client'
import type { League, LeagueDetail, LeagueMatchStarted } from './generated'

// ---------- Leagues (per-user, authenticated) ----------
//
// A pod / league tracker on top of the life counter: a roster, rounds of pairings, and
// standings + per-deck win rates the server *derives* from the life-counter games the matches
// are played as. Like the life counter, a league is a per-user container nested under
// `/api/tools/{game}/leagues/{leagueId}`, and every roster / match call is scoped under it — the
// server proves the league is the caller's first, so a foreign id is a 404.
//
// Every write but `start` and `delete league` echoes the whole `LeagueDetail`, so the
// composables adopt it into the cache instead of refetching (`composables/useLeagues.ts`).

export type {
  AddLeaguePlayerRequest,
  AttachLeagueMatchRequest,
  CreateLeagueMatchRequest,
  CreateLeagueRequest,
  CreateLeagueRoundRequest,
  League,
  LeagueDeckRecord,
  LeagueDetail,
  LeagueMatch,
  LeagueMatchSeat,
  LeagueMatchStarted,
  LeaguePlayer,
  LeagueRound,
  LeagueStanding,
  LifeLeagueRef,
  UpdateLeaguePlayerRequest,
  UpdateLeagueRequest,
} from './generated'

/** A league's lifecycle: open for rounds, or closed (frozen for roster / match writes). */
export type LeagueStatus = 'active' | 'finished'

/** A match's derived state — never stored, always read off its linked life game. */
export type LeagueMatchState = 'bye' | 'pending' | 'active' | 'finished'

/** How the server draws a round. */
export type LeaguePairingMethod = 'swiss' | 'random'

// The request bodies are spelled out with optional fields rather than reusing the generated
// shapes: ts-rs renders a Rust `Option<T>` as `T | null`, which would force every caller to send
// an explicit null for each field it leaves at the server's default (the `life.ts` precedent).

/** Body for creating a league. Everything but `name` has a server default. */
export interface NewLeagueBody {
  name: string
  format?: string
  pod_size?: number
  starting_life?: number
  win_points?: number
  draw_points?: number
  loss_points?: number
  /** The initial roster, by name. */
  players?: string[]
}

/** Header / status patch. Absent = unchanged; a blank `format` clears it. */
export interface LeaguePatchBody {
  name?: string
  format?: string
  pod_size?: number
  starting_life?: number
  win_points?: number
  draw_points?: number
  loss_points?: number
  status?: LeagueStatus
}

/** A new roster member, optionally with a default deck **or** commander. */
export interface NewLeaguePlayerBody {
  name: string
  deck_id?: number | null
  commander_card_id?: string | null
}

/**
 * A roster patch. Absent = unchanged; `deck_id` / `commander_card_id` take `null` to unlink, and
 * linking one clears the other server-side (naming both is a 422).
 */
export interface LeaguePlayerPatchBody {
  name?: string
  deck_id?: number | null
  commander_card_id?: string | null
  dropped?: boolean
}

/** Draw the next round. `pod_size` overrides the league's for this round only. */
export interface PairRoundBody {
  method?: LeaguePairingMethod
  pod_size?: number
}

/** A hand-made pod (one member = a bye), filed under `round` (absent = the latest). */
export interface NewLeagueMatchBody {
  player_ids: number[]
  round?: number
}

/** Turn one of the caller's life games into a match (seats matched to members by name). */
export interface AttachLeagueMatchBody {
  session_id: number
  round?: number
}

const base = (game: string): string => `/api/tools/${encodeURIComponent(game)}/leagues`
const leagueBase = (game: string, leagueId: number): string => `${base(game)}/${leagueId}`

// ----- Leagues -----

/** The caller's leagues for a game, newest first, each with its counts. */
export function getLeagues(token: string, game: string): Promise<{ data: League[] }> {
  return request<{ data: League[] }>(base(game), { token })
}

/** One league in full: header, roster, standings, rounds and per-deck records. */
export function getLeague(token: string, game: string, leagueId: number): Promise<LeagueDetail> {
  return request<LeagueDetail>(leagueBase(game, leagueId), { token })
}

export function createLeague(
  token: string,
  game: string,
  body: NewLeagueBody,
): Promise<LeagueDetail> {
  return request<LeagueDetail>(base(game), { method: 'POST', body, token })
}

/** Edit the header, or finish / reopen (`status`). Allowed on a finished league. */
export function updateLeague(
  token: string,
  game: string,
  leagueId: number,
  body: LeaguePatchBody,
): Promise<LeagueDetail> {
  return request<LeagueDetail>(leagueBase(game, leagueId), { method: 'PATCH', body, token })
}

/** Delete a league with its roster and matches. Its life games are kept (links cleared). */
export function deleteLeague(token: string, game: string, leagueId: number): Promise<void> {
  return request<void>(leagueBase(game, leagueId), { method: 'DELETE', token })
}

// ----- Roster -----

export function addLeaguePlayer(
  token: string,
  game: string,
  leagueId: number,
  body: NewLeaguePlayerBody,
): Promise<LeagueDetail> {
  return request<LeagueDetail>(`${leagueBase(game, leagueId)}/players`, {
    method: 'POST',
    body,
    token,
  })
}

export function updateLeaguePlayer(
  token: string,
  game: string,
  leagueId: number,
  playerId: number,
  body: LeaguePlayerPatchBody,
): Promise<LeagueDetail> {
  return request<LeagueDetail>(`${leagueBase(game, leagueId)}/players/${playerId}`, {
    method: 'PATCH',
    body,
    token,
  })
}

/** Remove a member. `409` once they are in any match (a bye included) — drop them instead. */
export function removeLeaguePlayer(
  token: string,
  game: string,
  leagueId: number,
  playerId: number,
): Promise<LeagueDetail> {
  return request<LeagueDetail>(`${leagueBase(game, leagueId)}/players/${playerId}`, {
    method: 'DELETE',
    token,
  })
}

// ----- Rounds + matches -----

/** Draw the next round. `409` while the latest round has a pending / active match. */
export function pairLeagueRound(
  token: string,
  game: string,
  leagueId: number,
  body: PairRoundBody,
): Promise<LeagueDetail> {
  return request<LeagueDetail>(`${leagueBase(game, leagueId)}/rounds`, {
    method: 'POST',
    body,
    token,
  })
}

export function createLeagueMatch(
  token: string,
  game: string,
  leagueId: number,
  body: NewLeagueMatchBody,
): Promise<LeagueDetail> {
  return request<LeagueDetail>(`${leagueBase(game, leagueId)}/matches`, {
    method: 'POST',
    body,
    token,
  })
}

/** `409` when the game is already a match in any league. */
export function attachLeagueMatch(
  token: string,
  game: string,
  leagueId: number,
  body: AttachLeagueMatchBody,
): Promise<LeagueDetail> {
  return request<LeagueDetail>(`${leagueBase(game, leagueId)}/matches/attach`, {
    method: 'POST',
    body,
    token,
  })
}

/** Remove a match (or a bye). Its life game is kept; only the seats' links are cleared. */
export function deleteLeagueMatch(
  token: string,
  game: string,
  leagueId: number,
  matchId: number,
): Promise<LeagueDetail> {
  return request<LeagueDetail>(`${leagueBase(game, leagueId)}/matches/${matchId}`, {
    method: 'DELETE',
    token,
  })
}

/** Open the life game for a pending match and link it — answers both, to navigate to the game. */
export function startLeagueMatch(
  token: string,
  game: string,
  leagueId: number,
  matchId: number,
): Promise<LeagueMatchStarted> {
  return request<LeagueMatchStarted>(`${leagueBase(game, leagueId)}/matches/${matchId}/start`, {
    method: 'POST',
    token,
  })
}
