import { request } from './client'
import type { SetStats } from './generated'

// ---------- Set stats (public) ----------
//
// `GET /api/games/{game}/sets/{code}/stats`: one set's catalog statistics — colour, rarity,
// mana-curve and card-type mix, top keywords and artists, new cards vs reprints, and the cost
// of one copy of each printing with its five dearest printings. Catalog data, the same for
// every visitor (never the per-user owned counts the set page reads separately), so it is CDN +
// ETag cached like the set's other reads. Gameplay stats count distinct cards; rarity, artists
// and cost count printings — each field's doc says which.

export type {
  SetArtist,
  SetCost,
  SetReprints,
  SetStatBucket,
  SetStats,
  SetValueCard,
} from './generated'

/** The stats path for one set. */
export function setStatsPath(game: string, code: string): string {
  return `/api/games/${encodeURIComponent(game)}/sets/${encodeURIComponent(code)}/stats`
}

export function getSetStats(game: string, code: string, signal?: AbortSignal): Promise<SetStats> {
  return request<SetStats>(setStatsPath(game, code), { signal })
}
