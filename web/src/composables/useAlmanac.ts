import type { Ref } from 'vue'
import { useQuery } from '@tanstack/vue-query'
import {
  getAlmanacColorPie,
  getAlmanacFunctionTags,
  getAlmanacRecords,
  getAlmanacTimeline,
} from '@/lib/api'
import { STRUCTURAL_CATALOG_STALE_MS } from '@/lib/queryClient'

// The catalog-statistics reads: public `useQuery`s, the game ref inside the key so a change
// refetches. The almanac is computed once per catalog sync and carries no prices, so it stays
// fresh as long as the other structural catalog reads. A 404 (an unknown game) is not retried
// (the client's 4xx policy) — the page reads it as its soft-404 state.

export function useAlmanacTimeline(game: Ref<string>) {
  return useQuery({
    queryKey: ['almanac', 'timeline', game],
    queryFn: ({ signal }) => getAlmanacTimeline(game.value, signal),
    staleTime: STRUCTURAL_CATALOG_STALE_MS,
  })
}

export function useAlmanacRecords(game: Ref<string>) {
  return useQuery({
    queryKey: ['almanac', 'records', game],
    queryFn: ({ signal }) => getAlmanacRecords(game.value, signal),
    staleTime: STRUCTURAL_CATALOG_STALE_MS,
  })
}

export function useAlmanacColorPie(game: Ref<string>) {
  return useQuery({
    queryKey: ['almanac', 'color-pie', game],
    queryFn: ({ signal }) => getAlmanacColorPie(game.value, signal),
    staleTime: STRUCTURAL_CATALOG_STALE_MS,
  })
}

export function useAlmanacFunctionTags(game: Ref<string>) {
  return useQuery({
    queryKey: ['almanac', 'function-tags', game],
    queryFn: ({ signal }) => getAlmanacFunctionTags(game.value, signal),
    staleTime: STRUCTURAL_CATALOG_STALE_MS,
  })
}
