import { request } from './client'
import type { ArtistStats } from './generated'

// ---------- Artist & art-tag statistics (public) ----------
//
// `GET /api/games/{game}/stats/artists?sort`: the game's artist leaderboard (printings,
// distinct artworks, active years, most-printed artwork, signature art tags) and what its art
// depicts (the most common art-tag subjects and the broad categories). The same for every
// visitor, so CDN + ETag cached like the rest of the catalog. Without the art-tag data the tag
// fields are `null` (not loaded), never zeros.

export type {
  ArtTagRow,
  ArtTagStats,
  ArtistArtwork,
  ArtistLeaderboard,
  ArtistRow,
  ArtistStats,
  SignatureTag,
} from './generated'

/** The leaderboard orderings the endpoint answers; anything else is a 422. */
export type ArtistSort = 'printings' | 'illustrations'

/** The stats path for a game and ordering. The ordering is always sent, so one view is one
 * URL (the CDN entry a shared link hits is the one every other visitor warmed). */
export function artistStatsApiPath(game: string, sort: ArtistSort): string {
  const search = new URLSearchParams({ sort })
  return `/api/games/${encodeURIComponent(game)}/stats/artists?${search}`
}

export function getArtistStats(
  game: string,
  sort: ArtistSort,
  signal?: AbortSignal,
): Promise<ArtistStats> {
  return request<ArtistStats>(artistStatsApiPath(game, sort), { signal })
}
