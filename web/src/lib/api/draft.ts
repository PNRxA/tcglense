import { request } from './client'
import type {
  DraftDeckResponse,
  DraftPickRequest,
  DraftSessionList,
  DraftSessionView,
  Page,
  Product,
  SaveDraftDeckRequest,
  StartDraftRequest,
} from './generated'

// ---------- The draft table (`/api/tools/{game}/draft/...`) ----------
//
// A booster draft against server-side bots. Every route is session-only (an API key is a
// 403), so every call takes the session `token` first, like the play host's routes. The wire
// types are generated from the Rust DTOs and re-exported here so importers keep the
// `@/lib/api` entrypoint.

export type {
  DraftBasicLands,
  DraftBotSeat,
  DraftCardView,
  DraftDeckResponse,
  DraftDeckSummary,
  DraftPickRequest,
  DraftSessionList,
  DraftSessionSummary,
  DraftSessionView,
  SaveDraftDeckRequest,
  StartDraftRequest,
} from './generated'

/** Seats at the table, the user's included — mirrors `draft::MIN_PLAYERS`/`MAX_PLAYERS`. */
export const DRAFT_MIN_PLAYERS = 2
export const DRAFT_MAX_PLAYERS = 8
export const DRAFT_DEFAULT_PLAYERS = 8
/** Packs each seat opens (the rounds) — mirrors `draft::MIN_PACKS`/`MAX_PACKS`. */
export const DRAFT_MIN_PACKS = 1
export const DRAFT_MAX_PACKS = 6
export const DRAFT_DEFAULT_PACKS = 3
/** The highest `seat` a bot has (seat 0 is the user's own) — the MCP `draft_seat` bound. */
export const DRAFT_MAX_BOT_SEAT = DRAFT_MAX_PLAYERS - 1

export interface DraftProductParams {
  q?: string
  page?: number
  pageSize?: number
}

const base = (game: string): string => `/api/tools/${encodeURIComponent(game)}/draft`
const sessionBase = (game: string, id: number): string => `${base(game)}/sessions/${id}`

/** Products a draft can be opened from (every booster draft-style), newest first. */
export function listDraftProducts(
  token: string,
  game: string,
  params: DraftProductParams = {},
): Promise<Page<Product>> {
  const query = new URLSearchParams()
  if (params.q) query.set('q', params.q)
  if (params.page !== undefined) query.set('page', String(params.page))
  if (params.pageSize !== undefined) query.set('page_size', String(params.pageSize))
  const qs = query.toString()
  return request<Page<Product>>(`${base(game)}/products${qs ? `?${qs}` : ''}`, { token })
}

/** Deal a draft and sit down at seat 0. */
export function startDraft(
  token: string,
  game: string,
  body: StartDraftRequest,
): Promise<DraftSessionView> {
  return request<DraftSessionView>(`${base(game)}/start`, { method: 'POST', body, token })
}

/** The caller's drafts for a game, newest first (unpaged — at most twenty). */
export function listDrafts(token: string, game: string): Promise<DraftSessionList> {
  return request<DraftSessionList>(`${base(game)}/sessions`, { token })
}

export function getDraft(token: string, game: string, id: number): Promise<DraftSessionView> {
  return request<DraftSessionView>(sessionBase(game, id), { token })
}

/** Delete a draft. A deck saved from it stays. */
export function deleteDraft(token: string, game: string, id: number): Promise<void> {
  return request<void>(sessionBase(game, id), { method: 'DELETE', token })
}

/**
 * Pick the card at `index` of the current pack. `pick_number` must echo the session's
 * current one — a stale tab or a lost race is a 409 and nothing is written.
 */
export function pickDraftCard(
  token: string,
  game: string,
  id: number,
  body: DraftPickRequest,
): Promise<DraftSessionView> {
  return request<DraftSessionView>(`${sessionBase(game, id)}/pick`, {
    method: 'POST',
    body,
    token,
  })
}

/** Save a finished draft as a new deck (saving again makes another one). */
export function saveDraftDeck(
  token: string,
  game: string,
  id: number,
  body: SaveDraftDeckRequest,
): Promise<DraftDeckResponse> {
  return request<DraftDeckResponse>(`${sessionBase(game, id)}/deck`, {
    method: 'POST',
    body,
    token,
  })
}
