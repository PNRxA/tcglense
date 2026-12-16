import { request } from './client'
import type { AlmanacColorPie, AlmanacRecords, AlmanacTimeline } from './generated'

// ---------- Catalog statistics, "the almanac" (public) ----------
//
// `GET /api/games/{game}/stats/{timeline,records,color-pie}`: the catalog by the numbers — its
// year-by-year shape, its superlatives and what each colour does by function tag. No query
// parameters and the same for every visitor, so each is one CDN + ETag cached URL. Every body
// carries the one `method` (what was counted and what was left out). An unknown game is a 404.

export type {
  AlmanacColorCounts,
  AlmanacColorPie,
  AlmanacExcluded,
  AlmanacKeywordCount,
  AlmanacKeywordTrend,
  AlmanacMethod,
  AlmanacPieTag,
  AlmanacRecord,
  AlmanacRecordEntry,
  AlmanacRecords,
  AlmanacSetTypeCount,
  AlmanacTimeline,
  AlmanacYear,
  AlmanacYearCount,
} from './generated'

/** The almanac's three endpoints, by their path segment. */
export type AlmanacView = 'timeline' | 'records' | 'color-pie'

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
