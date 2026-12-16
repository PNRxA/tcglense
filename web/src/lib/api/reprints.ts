import { request } from './client'
import type { ReprintStats } from './generated'

// ---------- Reprint watch (public) ----------
//
// `GET /api/games/{game}/stats/reprints`: catalog-wide reprint statistics — the cards with the
// most printings (basic lands ranked apart), reprinted cards whose newest printing is oldest,
// cards never reprinted, the Reserved List's size and cost, and the widest price gaps between a
// card's printings. No parameters and the same body for every visitor (computed once per price
// update, CDN + ETag cached like the rest of the catalog); an unknown game is a 404. Every list
// is capped at 25 rows with exact totals beside it, and every list may be empty.

export type {
  PriceGapCard,
  PriceGaps,
  ReprintCard,
  ReprintedCards,
  ReprintStats,
  ReservedList,
  ScopedCards,
} from './generated'

export function getReprintStats(game: string, signal?: AbortSignal): Promise<ReprintStats> {
  return request<ReprintStats>(`/api/games/${encodeURIComponent(game)}/stats/reprints`, {
    signal,
  })
}
