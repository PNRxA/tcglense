import { request } from './client'
import type { MarketTrends } from './generated'
import type { MoverMinPrice, MoverWindow } from './collection'

// ---------- Market trends (public) ----------
//
// `GET /api/games/{game}/trends?window&min_price`: the catalog-wide market trends — what moved
// across every card printing and sealed product between two daily price snapshots, with the
// compared market's totals, each series' window-independent total value, the breadth, the
// rarity / price-tier / set breakdowns and the top movers by dollars and by percent. The same for every visitor (nothing per-user rides it), so
// it is CDN + ETag cached like the rest of the catalog. A history too short for the window is
// a well-formed answer (`baseline: null`, every list empty), never an error.

export type {
  MarketTotal,
  MarketTrends,
  SealedTrends,
  SinglesTrends,
  TrendBucket,
  TrendCardMover,
  TrendProductMover,
  TrendSet,
  TrendStats,
} from './generated'

/** The windows the trends endpoint answers: the collection movers' tokens minus `all_time`
 * (an unbounded catalog-wide scan the endpoint refuses with a 422). */
export type TrendWindow = Exclude<MoverWindow, 'all_time'>

/** The baseline floors (whole USD) the percentage lists accept — the collection movers' own
 * `MoverMinPrice` vocabulary; anything else is a 422. */
export type TrendMinPrice = MoverMinPrice

/** The trends path for a game, window and floor. Both parameters are always sent, so one view
 * is one URL (the CDN entry a shared link hits is the one every other visitor warmed). */
export function marketTrendsPath(
  game: string,
  window: TrendWindow,
  minPrice: TrendMinPrice,
): string {
  const search = new URLSearchParams({ window, min_price: String(minPrice) })
  return `/api/games/${encodeURIComponent(game)}/trends?${search}`
}

export function getMarketTrends(
  game: string,
  window: TrendWindow,
  minPrice: TrendMinPrice,
  signal?: AbortSignal,
): Promise<MarketTrends> {
  return request<MarketTrends>(marketTrendsPath(game, window, minPrice), { signal })
}
