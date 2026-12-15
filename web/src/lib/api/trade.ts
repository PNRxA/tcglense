import { request } from './client'
import type { TradeMatches, TradeMode } from './generated'

export type {
  TradeFavour,
  TradeFinish,
  TradeLine,
  TradeMatches,
  TradeMode,
  TradePick,
  TradePickRow,
  TradeSide,
  TradeSideTotals,
  TradeSuggestion,
} from './generated'

// ---------- The trade matcher (per-user, authenticated) ----------
//
// The caller's wish list against a friend's **public** collection, both ways, plus a trade
// suggested that is fair on price (`GET /api/wishlist/{game}/trade/{handle}`). An unknown
// handle and a friend whose collection isn't public are the one 404; the caller's own handle
// is a 422. A per-user Analytics-class read, `no-store`.

/** Relative `/api/wishlist/{game}/trade/{handle}` path; `mode` rides the query only when it
 * isn't the server's default (`card`). */
export function wishlistTradePath(game: string, handle: string, mode: TradeMode = 'card'): string {
  const base = `/api/wishlist/${encodeURIComponent(game)}/trade/${encodeURIComponent(handle)}`
  return mode === 'card' ? base : `${base}?mode=${mode}`
}

/** What the caller and the owner of `handle` could trade in `game`: "they have, you want"
 * (`receive`), "you have, they want" (`give` — `available: false` when their wish list isn't
 * public) and the suggested trade (`null` when a side has nothing priced). */
export function getWishlistTrade(
  token: string,
  game: string,
  handle: string,
  mode: TradeMode = 'card',
): Promise<TradeMatches> {
  return request<TradeMatches>(wishlistTradePath(game, handle, mode), { token })
}
