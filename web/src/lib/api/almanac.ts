import { request } from './client'
import type {
  AlmanacColorPie,
  AlmanacFunctionTags,
  AlmanacRecords,
  AlmanacTimeline,
} from './generated'

// ---------- Catalog statistics, "the almanac" (public) ----------
//
// `GET /api/games/{game}/stats/{timeline,records,color-pie,function-tags}`: the catalog by the
// numbers — its year-by-year shape, its superlatives, what each colour does by function tag, and
// the whole function-tag vocabulary over the counted cards. No query
// parameters and the same for every visitor, so each is one CDN + ETag cached URL. Every body
// carries the one `method` (what was counted and what was left out). An unknown game is a 404.

export type {
  AlmanacBucketCount,
  AlmanacBucketShare,
  AlmanacColorCounts,
  AlmanacColorPie,
  AlmanacExcluded,
  AlmanacFunctionTag,
  AlmanacFunctionTags,
  AlmanacKeywordCount,
  AlmanacKeywordTrend,
  AlmanacMethod,
  AlmanacPieTag,
  AlmanacRecord,
  AlmanacRecordEntry,
  AlmanacRecords,
  AlmanacSetTypeCount,
  AlmanacTagTrend,
  AlmanacTagYear,
  AlmanacTimeline,
  AlmanacYear,
  AlmanacYearCount,
} from './generated'

/** The almanac's three endpoints, by their path segment. */
export type AlmanacView = 'timeline' | 'records' | 'color-pie' | 'function-tags'

export function almanacPath(game: string, view: AlmanacView): string {
  return `/api/games/${encodeURIComponent(game)}/stats/${view}`
}

export function getAlmanacTimeline(game: string, signal?: AbortSignal): Promise<AlmanacTimeline> {
  return request<AlmanacTimeline>(almanacPath(game, 'timeline'), { signal })
}

export function getAlmanacRecords(game: string, signal?: AbortSignal): Promise<AlmanacRecords> {
  return request<AlmanacRecords>(almanacPath(game, 'records'), { signal })
}

export function getAlmanacColorPie(game: string, signal?: AbortSignal): Promise<AlmanacColorPie> {
  return request<AlmanacColorPie>(almanacPath(game, 'color-pie'), { signal })
}

export function getAlmanacFunctionTags(
  game: string,
  signal?: AbortSignal,
): Promise<AlmanacFunctionTags> {
  return request<AlmanacFunctionTags>(almanacPath(game, 'function-tags'), { signal })
}
